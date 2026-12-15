#include "session.h"
#include "client.h"

#include <stdio.h>

static const char *reason_name(uint32_t reason) {
	switch (reason) {
	case KTRACE_STOP_REQUEST:
		return "request";
	case KTRACE_STOP_RETURN:
		return "return";
	case KTRACE_STOP_LIMIT:
		return "step-limit";
	case KTRACE_STOP_LOOP:
		return "loop-limit";
	case KTRACE_STOP_RANGE:
		return "range-exit";
	case KTRACE_STOP_ERROR:
		return "error";
	default:
		return "unknown";
	}
}

static void print_drops(uint64_t total, uint64_t snap) {
	printf("dropped=%llu(insn=%llu snap=%llu)", (unsigned long long)total,
		(unsigned long long)(total >= snap ? total - snap : 0), (unsigned long long)snap);
}

static const char *qv_coverage_name(const struct ktrace_status_rsp *st,
	uint32_t cfg_flags, int has_cfg, int incomplete) {
	if (st->hdr.abi_minor < KTRACE_ABI_VEC_STATS_MINOR ||
	    st->hdr.struct_size < sizeof(*st))
		return "unknown";
	if (has_cfg && (cfg_flags & KTRACE_CFG_NO_VEC))
		return "disabled";
	if (st->vec_missing)
		return "partial";
	if (!has_cfg || !st->total_steps || incomplete ||
	    st->running || st->dropped_records || st->dropped_snap ||
	    st->record_errors || st->slot_failures ||
	    st->stop_reason == KTRACE_STOP_ERROR)
		return "unknown";
	return "full";
}

static void print_qv_stats(const struct ktrace_status_rsp *st, uint32_t cfg_flags,
	int has_cfg, int incomplete) {
	const char *cov = qv_coverage_name(st, cfg_flags, has_cfg, incomplete);

	if (st->hdr.abi_minor < KTRACE_ABI_VEC_STATS_MINOR ||
	    st->hdr.struct_size < sizeof(*st)) {
		printf(" qv_coverage=%s qv_missing=unknown", cov);
		return;
	}
	if (has_cfg && (cfg_flags & KTRACE_CFG_NO_VEC)) {
		printf(" qv_coverage=%s qv_missing=0", cov);
		return;
	}
	printf(" qv_coverage=%s qv_missing=%llu", cov,
		(unsigned long long)st->vec_missing);
}

static void print_accounting(const struct ktrace_status_rsp *st, uint32_t cfg_flags,
	int has_cfg, int incomplete) {
	printf(" abi=%u.%u", st->hdr.abi_major, st->hdr.abi_minor);
	print_qv_stats(st, cfg_flags, has_cfg, incomplete);
	if (st->hdr.struct_size < KTRACE_STATUS_V4_SIZE) {
		printf(" accounting=unavailable");
		return;
	}
	printf(" reason=%s produced=%llu slot_failures=%llu record_errors=%llu loop_breaks=%llu",
		reason_name(st->stop_reason), (unsigned long long)st->produced_bytes,
		(unsigned long long)st->slot_failures, (unsigned long long)st->record_errors,
		(unsigned long long)st->loop_breaks);
	if (st->hdr.abi_minor >= KTRACE_ABI_SNAP_STATS_MINOR || st->snap_read_errors)
		printf(" snap_read_errors=%u", st->snap_read_errors);
}

void kt_print_status(const struct ktrace_status_rsp *st) {
	printf("running=%u waiting_mmap=%u pid=%d base=0x%llx entry=0x%llx active_threads=%u total_steps=%llu ",
		st->running, st->waiting_mmap, st->resolved_pid,
		(unsigned long long)st->resolved_base, (unsigned long long)st->resolved_entry_pc,
		st->active_threads, (unsigned long long)st->total_steps);
	print_drops(st->dropped_records, st->dropped_snap);
	printf(" atomic_skips=%llu ext_skips=%llu kver=0x%x btf=%u",
		(unsigned long long)st->atomic_skips, (unsigned long long)st->ext_skips,
		st->kernel_version, st->btf_ready);
	print_accounting(st, 0, 0, 0);
	putchar('\n');
}

static void check_status(struct kt_session *s, struct kt_trailer_meta *meta,
	const struct ktrace_status_rsp *st) {
	meta->result_flags |= KT_RESULT_STATUS;
	meta->total_steps = st->total_steps;
	if (meta->dropped_records < st->dropped_records)
		meta->dropped_records = st->dropped_records;
	meta->dropped_snap = st->dropped_snap;
	meta->atomic_skips = st->atomic_skips;
	meta->ext_skips = st->ext_skips;
	if (st->running || meta->dropped_records || meta->dropped_snap)
		s->failed = 1;
	if (st->hdr.struct_size < KTRACE_STATUS_V4_SIZE)
		return;

	meta->result_flags |= KT_RESULT_ACCOUNTING;
	if (st->hdr.abi_minor >= KTRACE_ABI_SNAP_STATS_MINOR)
		meta->result_flags |= KT_RESULT_SNAP_READ_STATS;
	if (st->snap_read_errors) {
		meta->result_flags |= KT_RESULT_SNAP_READ_ERROR;
		meta->snap_read_errors = st->snap_read_errors;
	}
	if (st->hdr.abi_minor >= KTRACE_ABI_VEC_STATS_MINOR &&
	    st->hdr.struct_size >= sizeof(*st)) {
		meta->result_flags |= KT_RESULT_VEC_STATS;
		meta->vec_missing = st->vec_missing;
		if (st->vec_missing) {
			meta->result_flags |= KT_RESULT_VEC_MISSING;
			s->failed = 1;
		}
	}
	meta->produced_bytes = st->produced_bytes;
	meta->slot_failures = st->slot_failures;
	meta->record_errors = st->record_errors;
	meta->stop_reason = st->stop_reason;
	meta->loop_breaks = st->loop_breaks;
	if (st->produced_bytes != s->received) {
		fprintf(stderr, "byte count mismatch: produced=%llu received=%llu\n",
			(unsigned long long)st->produced_bytes, (unsigned long long)s->received);
		s->failed = 1;
	}
	if (st->record_errors || st->slot_failures || st->stop_reason == KTRACE_STOP_ERROR)
		s->failed = 1;
	if (st->loop_breaks || st->stop_reason == KTRACE_STOP_LOOP) {
		fprintf(stderr, "loop limit reached before function return\n");
		s->failed = 1;
	}
}

int kt_finish(struct kt_session *s, const struct kt_options *o) {
	struct ktrace_status_rsp st;
	struct kt_trailer_stats stats = {0};
	struct kt_trailer_meta meta = {
		.cntfrq = kt_read_cntfrq(),
		.cfg_flags = s->cfg.cfg_flags,
		.result_flags = s->flags,
		.dropped_records = s->dropped,
	};
	int rc = kt_client_status(&st);
	int restore_rc = kt_affinity_restore(&s->affinity);

	if (restore_rc)
		fprintf(stderr, "CPU affinity restore failed: %d\n", restore_rc);
	if (rc) {
		fprintf(stderr, "final status unavailable: %d\n", rc);
		s->failed = 1;
	} else {
		check_status(s, &meta, &st);
		if (!o->pid && st.resolved_pid > 0)
			kt_attached(s, &st, 1);
	}
	if (!s->received) {
		fprintf(stderr, "no records received\n");
		s->failed = 1;
	}
	if (s->header.target_pid > 0)
		kt_capture_proc_maps(s->header.target_pid, &s->maps);
	kt_maps_async_join(&s->maps_bg, &s->maps);
	if (s->failed)
		meta.result_flags |= KT_RESULT_PARTIAL;
	rc = kt_output_finish(&s->output, &s->header, &meta, &s->maps, o->include_syms,
		s->received, &stats);
	kt_maps_buf_free(&s->maps);
	printf("%s: bytes=%llu ", rc || s->failed ? "incomplete" : "stopped",
		(unsigned long long)meta.written_bytes);
	if (meta.result_flags & KT_RESULT_STATUS) {
		printf("steps=%llu ", (unsigned long long)meta.total_steps);
		print_drops(meta.dropped_records, meta.dropped_snap);
		printf(" atomic_skips=%llu ext_skips=%llu", (unsigned long long)meta.atomic_skips,
			(unsigned long long)meta.ext_skips);
	} else {
		printf("steps=unknown dropped=unknown observed_drops=%llu atomic_skips=unknown ext_skips=unknown",
			(unsigned long long)s->dropped);
	}
	printf(" peak_buf=%uMB alloc_buf=%uMB max_gap=%llums maps=%zuB syms=%u(%zuB) received=%llu",
		s->output.writer.peak_queued * KT_CHUNK_MB,
		s->output.writer.allocated_chunks * KT_CHUNK_MB,
		(unsigned long long)s->max_gap_ms, stats.maps_bytes, stats.sym_libs, stats.syms_bytes,
		(unsigned long long)s->received);
	if (meta.result_flags & KT_RESULT_STATUS)
		print_accounting(&st, s->cfg.cfg_flags, 1, rc || s->failed);
	if (s->flags & KT_RESULT_DURATION)
		printf(" stop=duration");
	if (s->flags & KT_RESULT_SIGNAL)
		printf(" stop=signal");
	putchar('\n');
	return rc || s->failed || restore_rc;
}

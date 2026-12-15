#include "ring.h"

#include <linux/errno.h>
#include <linux/string.h>
#include <log.h>

#include "kapi/kapi.h"

static struct kt_cpu_ring *g_rings;
_Static_assert(__builtin_offsetof(struct kt_cpu_ring, write_pos) == 8 &&
	__builtin_offsetof(struct kt_cpu_ring, read_pos) == 64 &&
	sizeof(struct kt_cpu_ring) == 128, "ring cursor cache-line layout");
static uint64_t g_record_errors;
static uint32_t g_snap_read_errors;
static uint64_t g_vec_missing;
static uint32_t g_ring_count;
static uint32_t g_drain_busy;
static uint32_t g_ring_ready;
static uint32_t g_drain_cursor;
static uint32_t g_backpressure_paused;
static uint64_t g_last_drain_ts;

static void ring_write_bytes(struct kt_cpu_ring *r, uint64_t pos,
	const void *src, uint32_t len) {
	uint32_t idx = (uint32_t)pos & r->ring_mask;
	uint32_t first = r->ring_bytes - idx;

	if (first >= len) {
		memcpy(r->data + idx, src, len);
	} else {
		memcpy(r->data + idx, src, first);
		memcpy(r->data, (const uint8_t *)src + first, len - first);
	}
}

static void ring_read_bytes(const struct kt_cpu_ring *r, uint64_t pos,
	void *dst, uint32_t len) {
	uint32_t idx = (uint32_t)pos & r->ring_mask;
	uint32_t first = r->ring_bytes - idx;

	if (first >= len) {
		memcpy(dst, r->data + idx, len);
	} else {
		memcpy(dst, r->data + idx, first);
		memcpy((uint8_t *)dst + first, r->data, len - first);
	}
}

static int ring_copy_chunk_to_user(const struct kt_cpu_ring *r, uint64_t pos,
	uint8_t *user_dst, uint32_t len) {
	uint32_t idx = (uint32_t)pos & r->ring_mask;
	uint32_t first = r->ring_bytes - idx;

	if (first >= len) {
		if (kapi_copy_to_user_bytes(user_dst, r->data + idx, (int)len) != (int)len)
			return -EFAULT;
		return 0;
	}

	if (kapi_copy_to_user_bytes(user_dst, r->data + idx, (int)first) != (int)first)
		return -EFAULT;
	if (kapi_copy_to_user_bytes(user_dst + first, r->data,
		(int)(len - first)) != (int)(len - first))
		return -EFAULT;
	return 0;
}

static int ring_alloc_buffers(uint32_t cpus, uint32_t per_cpu_bytes) {
	uint32_t i;

	for (i = 0; i < cpus; i++) {
		g_rings[i].data = kapi_vzalloc(per_cpu_bytes);
		if (!g_rings[i].data) {
			while (i > 0) {
				i--;
				kapi_vfree(g_rings[i].data);
				g_rings[i].data = 0;
				g_rings[i].ring_bytes = 0;
				g_rings[i].ring_mask = 0;
			}
			return -ENOMEM;
		}
		g_rings[i].ring_bytes = per_cpu_bytes;
		g_rings[i].ring_mask = per_cpu_bytes - 1u;
	}
	return 0;
}

int ring_init(void) {
	uint32_t cpus = kapi_cpu_count();
	uint32_t per_cpu;

	if (!cpus || cpus > KT_MAX_CPU_MAP)
		cpus = KT_MAX_CPU_MAP;

	g_rings = kapi_vzalloc(KT_MAX_CPU_MAP * sizeof(*g_rings));
	if (!g_rings)
		return -ENOMEM;
	g_ring_count = cpus;
	g_drain_busy = 0;
	g_ring_ready = 0;
	g_drain_cursor = 0;
	__atomic_store_n(&g_record_errors, 0, __ATOMIC_RELAXED);
	__atomic_store_n(&g_snap_read_errors, 0, __ATOMIC_RELAXED);
	__atomic_store_n(&g_vec_missing, 0, __ATOMIC_RELAXED);
	__atomic_store_n(&g_backpressure_paused, 0u, __ATOMIC_RELEASE);
	__atomic_store_n(&g_last_drain_ts, kapi_timestamp(), __ATOMIC_RELEASE);

	per_cpu = (uint64_t)cpus * KT_RING_CPU_BYTES_LARGE <= KT_RING_MAX_TOTAL_BYTES ?
		KT_RING_CPU_BYTES_LARGE : KT_RING_CPU_BYTES_MED;

	while (per_cpu >= KT_RING_CPU_BYTES_MIN) {
		if (ring_alloc_buffers(cpus, per_cpu) == 0) {
			__atomic_store_n(&g_ring_ready, 1u, __ATOMIC_RELEASE);
			logi("ring ready cpus=%u per_cpu=%uMB\n", cpus, per_cpu >> 20);
			return 0;
		}
		per_cpu >>= 1;
	}

	ring_exit();
	return -ENOMEM;
}

void ring_exit(void) {
	uint32_t i;

	__atomic_store_n(&g_ring_ready, 0u, __ATOMIC_RELEASE);
	while (__atomic_load_n(&g_drain_busy, __ATOMIC_ACQUIRE))
		__atomic_signal_fence(__ATOMIC_ACQUIRE);

	if (!g_rings)
		return;
	for (i = 0; i < KT_MAX_CPU_MAP; i++) {
		if (g_rings[i].data) {
			kapi_vfree(g_rings[i].data);
			g_rings[i].data = 0;
		}
		g_rings[i].write_pos = 0;
		g_rings[i].read_pos = 0;
		g_rings[i].cached_read_pos = 0;
		g_rings[i].ring_bytes = 0;
		g_rings[i].ring_mask = 0;
		g_rings[i].dropped = 0;
		g_rings[i].dropped_snap = 0;
		g_rings[i].drained_dropped = 0;
	}
	kapi_vfree(g_rings);
	g_rings = 0;
	g_ring_count = 0;
}

int ring_reset(void) {
	uint32_t i;

	if (__atomic_exchange_n(&g_drain_busy, 1u, __ATOMIC_ACQ_REL))
		return -EBUSY;

	g_drain_cursor = 0;
	__atomic_store_n(&g_record_errors, 0, __ATOMIC_RELAXED);
	__atomic_store_n(&g_snap_read_errors, 0, __ATOMIC_RELAXED);
	__atomic_store_n(&g_vec_missing, 0, __ATOMIC_RELAXED);
	__atomic_store_n(&g_backpressure_paused, 0u, __ATOMIC_RELEASE);
	__atomic_store_n(&g_last_drain_ts, kapi_timestamp(), __ATOMIC_RELEASE);
	for (i = 0; i < KT_MAX_CPU_MAP; i++) {
		__atomic_store_n(&g_rings[i].read_pos, 0, __ATOMIC_RELEASE);
		__atomic_store_n(&g_rings[i].write_pos, 0, __ATOMIC_RELEASE);
		g_rings[i].cached_read_pos = 0;
		__atomic_store_n(&g_rings[i].dropped, 0, __ATOMIC_RELEASE);
		__atomic_store_n(&g_rings[i].dropped_snap, 0, __ATOMIC_RELEASE);
		g_rings[i].drained_dropped = 0;
	}
	__atomic_store_n(&g_drain_busy, 0u, __ATOMIC_RELEASE);
	return 0;
}

static int record_error(int err) {
	__atomic_add_fetch(&g_record_errors, 1, __ATOMIC_RELAXED);
	return err;
}

int ring_try_push_irqoff(uint16_t cpu, const struct ktrace_record_hdr *hdr,
	const uint64_t *reg_vals, uint32_t reg_count) {
	struct kt_cpu_ring *r;
	uint32_t payload_bytes;
	uint32_t rec_len;
	uint64_t w;
	uint64_t rd;

	if (!__atomic_load_n(&g_ring_ready, __ATOMIC_ACQUIRE))
		return record_error(-ENODEV);
	if (!hdr || cpu >= KT_MAX_CPU_MAP || reg_count > KTRACE_REG_COUNT)
		return record_error(-EINVAL);

	r = &g_rings[cpu];
	if (!r->data)
		return record_error(-ENODEV);

	payload_bytes = reg_count * (uint32_t)sizeof(uint64_t);
	rec_len = (uint32_t)sizeof(*hdr) + payload_bytes;

	w = __atomic_load_n(&r->write_pos, __ATOMIC_RELAXED);
	rd = r->cached_read_pos;
	if (r->ring_bytes - (w - rd) < rec_len) {
		rd = __atomic_load_n(&r->read_pos, __ATOMIC_ACQUIRE);
		r->cached_read_pos = rd;
		if (r->ring_bytes - (w - rd) < rec_len)
			return -ENOSPC;
	}

	{
		uint32_t idx = (uint32_t)w & r->ring_mask;
		if (__builtin_expect(idx + rec_len <= r->ring_bytes, 1)) {
			struct ktrace_record_hdr *hdst =
				(struct ktrace_record_hdr *)(r->data + idx);
			uint64_t *vdst = (uint64_t *)(hdst + 1);
			uint32_t i;

			hdst->timestamp = hdr->timestamp;
			hdst->pc = hdr->pc;
			hdst->reg_mask = hdr->reg_mask;
			hdst->tid = hdr->tid;
			hdst->insn = hdr->insn;
			hdst->cpu = hdr->cpu;
			hdst->flags = hdr->flags;
			hdst->invocation_id = hdr->invocation_id;
			for (i = 0; i < reg_count; i++)
				vdst[i] = reg_vals[i];
		} else {
			ring_write_bytes(r, w, hdr, (uint32_t)sizeof(*hdr));
			if (payload_bytes)
				ring_write_bytes(r, w + sizeof(*hdr), reg_vals, payload_bytes);
		}
	}

	__atomic_store_n(&r->write_pos, w + rec_len, __ATOMIC_RELEASE);
	return 0;
}

int ring_check_space_irqoff(uint16_t cpu, uint32_t need_bytes) {
	struct kt_cpu_ring *r;
	uint64_t w;
	uint64_t rd;

	if (!__atomic_load_n(&g_ring_ready, __ATOMIC_ACQUIRE) || cpu >= KT_MAX_CPU_MAP)
		return -ENODEV;
	r = &g_rings[cpu];
	if (!r->data)
		return -ENODEV;
	w = __atomic_load_n(&r->write_pos, __ATOMIC_RELAXED);
	rd = r->cached_read_pos;
	if (r->ring_bytes - (w - rd) >= need_bytes)
		return 0;
	rd = __atomic_load_n(&r->read_pos, __ATOMIC_ACQUIRE);
	r->cached_read_pos = rd;
	return r->ring_bytes - (w - rd) >= need_bytes ? 0 : -ENOSPC;
}

int ring_has_headroom_irqoff(uint16_t cpu, uint32_t need_bytes, uint32_t reserve_shift) {
	struct kt_cpu_ring *r;
	uint64_t w;
	uint64_t rd;
	uint64_t req;

	if (!__atomic_load_n(&g_ring_ready, __ATOMIC_ACQUIRE) || cpu >= KT_MAX_CPU_MAP)
		return 0;
	r = &g_rings[cpu];
	if (!r->data)
		return 0;
	req = (uint64_t)need_bytes + (uint64_t)(r->ring_bytes >> reserve_shift);
	w = __atomic_load_n(&r->write_pos, __ATOMIC_RELAXED);
	rd = r->cached_read_pos;
	if (r->ring_bytes - (w - rd) >= req)
		return 1;
	rd = __atomic_load_n(&r->read_pos, __ATOMIC_ACQUIRE);
	r->cached_read_pos = rd;
	return r->ring_bytes - (w - rd) >= req;
}

int ring_above_high_water_irqoff(uint16_t cpu) {
	struct kt_cpu_ring *r;
	uint64_t w;
	uint64_t rd;
	uint64_t high;

	if (!__atomic_load_n(&g_ring_ready, __ATOMIC_ACQUIRE) || cpu >= KT_MAX_CPU_MAP)
		return 0;
	r = &g_rings[cpu];
	if (!r->data)
		return 0;
	high = (uint64_t)(r->ring_bytes >> 1) + (uint64_t)(r->ring_bytes >> 3);
	w = __atomic_load_n(&r->write_pos, __ATOMIC_RELAXED);
	rd = r->cached_read_pos;
	if (w - rd < high)
		return 0;
	rd = __atomic_load_n(&r->read_pos, __ATOMIC_ACQUIRE);
	r->cached_read_pos = rd;
	return w - rd >= high;
}

int ring_above_low_water(uint16_t cpu) {
	struct kt_cpu_ring *r;
	uint64_t w;
	uint64_t rd;
	uint64_t low;

	if (!__atomic_load_n(&g_ring_ready, __ATOMIC_ACQUIRE) || cpu >= g_ring_count)
		return 0;
	r = &g_rings[cpu];
	if (!r->data)
		return 0;
	low = (uint64_t)(r->ring_bytes >> KT_RING_BP_LOW_SHIFT);
	w = __atomic_load_n(&r->write_pos, __ATOMIC_ACQUIRE);
	rd = __atomic_load_n(&r->read_pos, __ATOMIC_ACQUIRE);
	return w > rd && (w - rd) > low;
}

int ring_drain_stalled(uint64_t max_stall_ms) {
	uint64_t freq;
	uint64_t max_ticks;
	uint64_t last;

	if (!max_stall_ms)
		return 0;
	freq = kapi_cntfrq();
	if (!freq)
		freq = KT_RING_FALLBACK_CNTFRQ;
	max_ticks = (freq * max_stall_ms) / 1000ULL;
	last = __atomic_load_n(&g_last_drain_ts, __ATOMIC_ACQUIRE);
	return kapi_timestamp() - last >= max_ticks;
}

void ring_account_snap_read_error(void) {
	uint32_t count = __atomic_load_n(&g_snap_read_errors, __ATOMIC_RELAXED);

	while (count != (uint32_t)-1 && !__atomic_compare_exchange_n(&g_snap_read_errors,
		&count, count + 1u, 0, __ATOMIC_RELAXED, __ATOMIC_RELAXED))
		;
}

void ring_account_vec_missing(void) {
	__atomic_add_fetch(&g_vec_missing, 1, __ATOMIC_RELAXED);
}

void ring_account_drop_irqoff(uint16_t cpu, uint16_t flags) {
	struct kt_cpu_ring *r;

	if (!__atomic_load_n(&g_ring_ready, __ATOMIC_ACQUIRE) || cpu >= KT_MAX_CPU_MAP)
		return;
	r = &g_rings[cpu];
	if (!r->data)
		return;
	__atomic_add_fetch(&r->dropped, 1, __ATOMIC_RELAXED);
	if (flags & KTRACE_REC_MEM_SNAP)
		__atomic_add_fetch(&r->dropped_snap, 1, __ATOMIC_RELAXED);
}

int ring_wait_space(uint16_t cpu, uint32_t need_bytes, uint64_t max_wait_ms,
	kt_ring_keep_waiting_fn_t keep_waiting) {
	struct kt_cpu_ring *r;
	uint64_t start;
	uint64_t max_ticks;
	uint64_t freq;

	if (!__atomic_load_n(&g_ring_ready, __ATOMIC_ACQUIRE) ||
	    __atomic_load_n(&g_backpressure_paused, __ATOMIC_ACQUIRE))
		return 0;
	if (cpu >= g_ring_count || !max_wait_ms)
		return 0;

	r = &g_rings[cpu];
	if (!r->data || need_bytes > r->ring_bytes)
		return 0;

	freq = kapi_cntfrq();
	if (!freq)
		freq = KT_RING_FALLBACK_CNTFRQ;
	max_ticks = (freq * max_wait_ms) / 1000ULL;
	start = kapi_timestamp();

	for (;;) {
		uint64_t w;
		uint64_t rd;

		if (keep_waiting && !keep_waiting())
			return 0;
		if (!__atomic_load_n(&g_ring_ready, __ATOMIC_ACQUIRE) ||
		    __atomic_load_n(&g_backpressure_paused, __ATOMIC_ACQUIRE))
			return 0;
		if (kapi_cpu_id() != cpu)
			return 1;

		w = __atomic_load_n(&r->write_pos, __ATOMIC_ACQUIRE);
		rd = __atomic_load_n(&r->read_pos, __ATOMIC_ACQUIRE);
		if (w >= rd && r->ring_bytes - (w - rd) >= need_bytes)
			return 1;

		if (kapi_timestamp() - start >= max_ticks) {
			__atomic_store_n(&g_backpressure_paused, 1u, __ATOMIC_RELEASE);
			return 0;
		}
		kapi_cpu_relax();
	}
}

int ring_drain_to_user(void *user_buf, uint32_t user_buf_size,
	uint32_t *out_written, uint32_t *out_dropped) {
	uint32_t written = 0;
	uint32_t dropped_delta = 0;
	uint32_t start_cpu;
	uint32_t i;
	int rc = 0;

	if (out_written)
		*out_written = 0;
	if (out_dropped)
		*out_dropped = 0;

	if (!__atomic_load_n(&g_ring_ready, __ATOMIC_ACQUIRE))
		return -ENODEV;
	if (!user_buf || user_buf_size < sizeof(struct ktrace_record_hdr))
		return -EINVAL;
	if (__atomic_exchange_n(&g_drain_busy, 1u, __ATOMIC_ACQ_REL))
		return -EBUSY;

	__atomic_store_n(&g_backpressure_paused, 0u, __ATOMIC_RELEASE);
	__atomic_store_n(&g_last_drain_ts, kapi_timestamp(), __ATOMIC_RELEASE);
	start_cpu = g_drain_cursor;
	for (i = 0; i < g_ring_count; i++) {
		uint32_t cpu = (start_cpu + i) % g_ring_count;
		struct kt_cpu_ring *r = &g_rings[cpu];
		uint64_t d;
		uint64_t rd;
		uint64_t w;
		uint64_t scan;
		uint32_t chunk = 0;
		uint32_t space;
		int corrupt = 0;

		if (!r->data)
			continue;

		d = __atomic_load_n(&r->dropped, __ATOMIC_RELAXED);
		if (d > r->drained_dropped) {
			uint64_t delta = d - r->drained_dropped;
			dropped_delta += (delta > 0xffffffffu) ? 0xffffffffu : (uint32_t)delta;
			r->drained_dropped = d;
		}

		rd = __atomic_load_n(&r->read_pos, __ATOMIC_RELAXED);
		w = __atomic_load_n(&r->write_pos, __ATOMIC_ACQUIRE);
		space = user_buf_size - written;
		if (w <= rd || space < sizeof(struct ktrace_record_hdr))
			continue;

		if (w - rd <= (uint64_t)space && w - rd <= r->ring_bytes) {
			chunk = (uint32_t)(w - rd);
		} else {
			scan = rd;
			while (scan + sizeof(struct ktrace_record_hdr) <= w) {
				struct ktrace_record_hdr hdr;
				uint32_t reg_count;
				uint32_t rec_len;

				ring_read_bytes(r, scan, &hdr, (uint32_t)sizeof(hdr));
				reg_count = (uint32_t)__builtin_popcountll(hdr.reg_mask);
				if (reg_count > KTRACE_REG_COUNT) {
					corrupt = 1;
					break;
				}
				rec_len = (uint32_t)sizeof(hdr) + reg_count * (uint32_t)sizeof(uint64_t);
				if (scan + rec_len > w || chunk + rec_len > space)
					break;
				scan += rec_len;
				chunk += rec_len;
			}
		}

		if (chunk > 0) {
			rc = ring_copy_chunk_to_user(r, rd, (uint8_t *)user_buf + written, chunk);
			if (rc)
				goto done;
			written += chunk;
			__atomic_store_n(&r->read_pos, rd + chunk, __ATOMIC_RELEASE);
		}

		if (corrupt) {
			__atomic_store_n(&r->read_pos, w, __ATOMIC_RELEASE);
			record_error(-EIO);
		}

		if (user_buf_size - written < KT_MAX_REC_BYTES) {
			g_drain_cursor = (cpu + 1u) % g_ring_count;
			break;
		}
	}

done:
	__atomic_store_n(&g_drain_busy, 0u, __ATOMIC_RELEASE);
	if (out_written)
		*out_written = written;
	if (out_dropped)
		*out_dropped = dropped_delta;
	return rc;
}

uint64_t ring_dropped_total(void) {
	uint64_t total = 0;
	uint32_t i;

	if (!g_rings)
		return 0;
	for (i = 0; i < KT_MAX_CPU_MAP; i++)
		total += __atomic_load_n(&g_rings[i].dropped, __ATOMIC_RELAXED);
	return total;
}

void ring_get_status(struct ktrace_status_rsp *out) {
	uint32_t i;

	out->dropped_records = ring_dropped_total();
	out->record_errors = __atomic_load_n(&g_record_errors, __ATOMIC_RELAXED);
	out->snap_read_errors = __atomic_load_n(&g_snap_read_errors, __ATOMIC_RELAXED);
	out->vec_missing = __atomic_load_n(&g_vec_missing, __ATOMIC_RELAXED);
	out->dropped_snap = 0;
	out->produced_bytes = 0;
	for (i = 0; i < g_ring_count; i++) {
		out->dropped_snap += __atomic_load_n(&g_rings[i].dropped_snap, __ATOMIC_RELAXED);
		out->produced_bytes += __atomic_load_n(&g_rings[i].write_pos, __ATOMIC_ACQUIRE);
	}
}

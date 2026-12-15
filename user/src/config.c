#include "session.h"
#include "client.h"
#include "resolve.h"
#include "snaprules.h"
#include "io.h"

#include <stdio.h>
#include <string.h>
#include <unistd.h>

static uint64_t host_page_size(void) {
	long ps = sysconf(_SC_PAGESIZE);
	return ps > 0 ? (uint64_t)ps : 4096ULL;
}

static int range_contains(const struct ktrace_config_req *cfg, uint64_t va) {
	for (uint32_t i = 0; i < cfg->range_count; i++) {
		if (va >= cfg->ranges[i].start && va < cfg->ranges[i].end)
			return 1;
	}
	return 0;
}

static int add_range(struct ktrace_config_req *cfg, uint64_t start, uint64_t end) {
	if (end <= start)
		return -1;
	for (uint32_t i = 0; i < cfg->range_count; i++) {
		if (cfg->ranges[i].start == start && cfg->ranges[i].end == end)
			return 0;
	}
	if (cfg->range_count >= KTRACE_MAX_RANGES)
		return -1;
	cfg->ranges[cfg->range_count].start = start;
	cfg->ranges[cfg->range_count].end = end;
	cfg->range_count++;
	return 0;
}

int kt_prepare(struct kt_session *session, const struct kt_options *o) {
	struct ktrace_config_req *cfg = &session->cfg;
	struct kt_trace_file_header *fhdr = &session->header;
	struct kt_elf_info elf_info = {0};
	const char *name = kt_path_basename(o->so_name);
	uint32_t target_uid = o->uid;
	int has_elf = 0;
	int rc;

	cfg->cfg_flags = o->flags;
	cfg->max_steps = o->max_steps;
	cfg->loop_limit = o->loop_limit;
	cfg->max_calls = o->max_calls;
	fhdr->magic = KTRACE_FILE_MAGIC;
	fhdr->version = KTRACE_FILE_VERSION;
	if (strlen(name) >= sizeof(fhdr->module_name)) {
		fprintf(stderr, "module name too long\n");
		return 1;
	}
	strcpy(fhdr->module_name, name);
	if (o->flags & KTRACE_CFG_DEFERRED_MMAP) {
		uint64_t page_size = host_page_size();
		if (o->pkg) {
			rc = kt_resolve_pkg_uid(o->pkg, &target_uid);
			if (rc != 0) {
				fprintf(stderr, "resolve_pkg_uid(%s) failed: %d\n", o->pkg, rc);
				return 1;
			}
		}
		if (o->so_path) {
			rc = kt_resolve_file_so(o->so_path, o->so_name, page_size, &elf_info);
			if (rc != 0) {
				fprintf(stderr, "resolve_file_so(%s) failed: %d\n", o->so_path, rc);
				return 1;
			}
			has_elf = 1;
		} else if (o->pkg) {
			rc = kt_resolve_pkg_so(o->pkg, o->so_name, page_size, &elf_info);
			if (rc != 0) {
				fprintf(stderr, "resolve_pkg_so(%s, %s) failed: %d\n", o->pkg, o->so_name, rc);
				return 1;
			}
			has_elf = 1;
		}

		cfg->target_uid = target_uid;

		if (has_elf) {
			cfg->cfg_flags |= KTRACE_CFG_MATCH_FILE_OFF;
			cfg->match_file_off = elf_info.trigger_file_off;
			cfg->match_seg_vaddr = elf_info.trigger_seg_vaddr;
			snprintf(cfg->match_name, sizeof(cfg->match_name), "%s", elf_info.match_name);
			for (uint32_t i = 0; i < elf_info.range_count; i++)
				if (add_range(cfg, elf_info.rel_ranges[i].start, elf_info.rel_ranges[i].end))
					goto invalid_range;
		} else {
			snprintf(cfg->match_name, sizeof(cfg->match_name), "%s", name);
		}

		if (o->has_entry)
			cfg->deferred_entry_off = o->entry;
	} else {
		struct kt_module_maps maps;
		rc = kt_resolve_module_maps(o->pid, o->so_name, &maps);
		if (rc != 0) {
			fprintf(stderr, "resolve_module_maps(%d, %s) failed: %d\n", o->pid, o->so_name, rc);
			return 1;
		}

		cfg->target_pid = o->pid;
		if (o->absolute)
			cfg->entry_pc = o->entry;
		else if (o->has_entry) {
			if (o->entry > UINT64_MAX - maps.base_addr)
				goto invalid_range;
			cfg->entry_pc = maps.base_addr + o->entry;
		}

		for (uint32_t i = 0; i < maps.range_count; i++)
			if (add_range(cfg, maps.exec_ranges[i].start, maps.exec_ranges[i].end))
				goto invalid_range;
		for (uint32_t i = 0; i < o->extra_count; i++)
			if (add_range(cfg, o->extra_ranges[i].start, o->extra_ranges[i].end))
				goto invalid_range;

		if (cfg->entry_pc) {
			uint64_t target_va = 0;
			if (kt_probe_trampoline_target(o->pid, cfg->entry_pc, &target_va) == 0 &&
			    !range_contains(cfg, target_va)) {
				struct ktrace_va_range vma;
				if (kt_resolve_va_vma(o->pid, target_va, &vma) == 0 &&
				    add_range(cfg, vma.start, vma.end) == 0) {
					printf("auto-added trampoline target vma: 0x%llx-0x%llx (target=0x%llx)\n",
						(unsigned long long)vma.start,
						(unsigned long long)vma.end,
						(unsigned long long)target_va);
				}
			}
		}

		fhdr->target_pid = o->pid;
		fhdr->module_base = maps.base_addr;
		fhdr->entry_pc = cfg->entry_pc;
		fhdr->range_count = cfg->range_count;
		for (uint32_t i = 0; i < cfg->range_count; i++)
			fhdr->ranges[i] = cfg->ranges[i];
		kt_capture_proc_maps(o->pid, &session->maps);
	}
	kt_snaprules_populate(cfg, o, session->maps.data);
	return 0;

invalid_range:
	fprintf(stderr, "invalid range or more than %u ranges\n", KTRACE_MAX_RANGES);
	return 1;
}

static void update_deferred_header(struct kt_trace_file_header *fhdr,
	const struct ktrace_config_req *cfg, const struct ktrace_status_rsp *st) {
	fhdr->target_pid = st->resolved_pid;
	fhdr->module_base = st->resolved_base;
	fhdr->entry_pc = st->resolved_entry_pc;
	if (cfg->range_count > 0) {
		fhdr->range_count = cfg->range_count;
		for (uint32_t i = 0; i < cfg->range_count && i < KTRACE_MAX_RANGES; i++) {
			fhdr->ranges[i].start = cfg->ranges[i].start + st->resolved_base;
			fhdr->ranges[i].end = cfg->ranges[i].end + st->resolved_base;
		}
	} else if (st->resolved_pid > 0) {
		struct kt_module_maps maps;
		if (kt_resolve_module_maps(st->resolved_pid, fhdr->module_name, &maps) == 0) {
			fhdr->range_count = maps.range_count;
			for (uint32_t i = 0; i < maps.range_count && i < KTRACE_MAX_RANGES; i++)
				fhdr->ranges[i] = maps.exec_ranges[i];
		}
	}
}

void kt_attached(struct kt_session *s, const struct ktrace_status_rsp *st, int final) {
	int first = !s->header.target_pid;

	update_deferred_header(&s->header, &s->cfg, st);
	if (!first)
		return;
	if (!final) {
		if (st->running && s->target_mask &&
		    kt_affinity_apply(&s->affinity, st->resolved_pid, s->target_mask))
			fprintf(stderr, "warning: could not apply all requested CPU masks\n");
		kt_maps_async_start(&s->maps_bg, st->resolved_pid);
	}
	printf("attached pid=%d base=0x%llx entry=0x%llx\n", st->resolved_pid,
		(unsigned long long)st->resolved_base,
		(unsigned long long)st->resolved_entry_pc);
	fflush(stdout);
}

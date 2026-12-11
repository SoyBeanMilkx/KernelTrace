#include "client.h"
#include "resolve.h"
#include "symbols.h"
#include "trailer.h"
#include "writer.h"

#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <time.h>
#include <unistd.h>

static volatile sig_atomic_t g_stop_signal = 0;

static void on_signal(int sig) {
	(void)sig;
	g_stop_signal = 1;
}

static uint64_t monotonic_sec(void) {
	struct timespec ts;

	if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0)
		return 0;
	return (uint64_t)ts.tv_sec;
}

static uint64_t monotonic_ms(void) {
	struct timespec ts;

	if (clock_gettime(CLOCK_MONOTONIC, &ts) != 0)
		return 0;
	return (uint64_t)ts.tv_sec * 1000ULL + (uint64_t)ts.tv_nsec / 1000000ULL;
}

static uint64_t host_page_size(void) {
	long ps = sysconf(_SC_PAGESIZE);
	return ps > 0 ? (uint64_t)ps : 4096ULL;
}

static const char *base_name_of(const char *path) {
	const char *base = path;

	for (const char *p = path; *p; p++) {
		if (*p == '/')
			base = p + 1;
	}
	return base;
}

static int parse_hex_u64(const char *s, uint64_t *out) {
	char *endp = NULL;
	unsigned long long v;

	if (!s || !s[0] || !out)
		return -1;
	if (s[0] == '0' && (s[1] == 'x' || s[1] == 'X'))
		s += 2;
	if (!s[0] || s[0] == '+' || s[0] == '-')
		return -1;
	v = strtoull(s, &endp, 16);
	if (!endp || *endp != '\0')
		return -1;
	*out = (uint64_t)v;
	return 0;
}

static void print_usage(const char *prog) {
	fprintf(stderr,
		"Usage:\n"
		"  %s ping\n"
		"  %s status\n"
		"  %s stop\n"
		"  %s unload-prep\n"
		"  %s sym-init\n"
		"  %s trace <pid> <so_name> [--entry <hex_off>] [--entry-va <hex_va>]\n"
		"        [--no-follow] [--module] [--range <start_hex>-<end_hex>] [--once]\n"
		"        [--no-snap] [--snap-raw] [--no-syms] [--pin-big] [--buf-mb <MB>]\n"
		"        [--max-steps <N>] [--loop-limit <N>] [--duration <sec>] [--out <file.ktr>]\n"
		"  %s trace --pkg <package> <so_name> [--entry <hex_off>] [--no-follow] [--module]\n"
		"        [--launch] [--once] [--no-snap] [--snap-raw] [--no-syms] [--pin-big]\n"
		"        [--so-path <path>] [--buf-mb <MB>] [--max-steps <N>] [--loop-limit <N>]\n"
		"        [--duration <sec>] [--out <file.ktr>]\n"
		"  %s trace --uid <uid> <so_name> [--so-path <path>] [--entry <hex_off>]\n"
		"        [--no-follow] [--module] [--once] [--no-snap] [--snap-raw] [--no-syms]\n"
		"        [--pin-big] [--buf-mb <MB>] [--max-steps <N>] [--loop-limit <N>]\n"
		"        [--duration <sec>] [--out <file.ktr>]\n",
		prog, prog, prog, prog, prog, prog, prog, prog);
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

static void on_deferred_attach(int *header_bound, struct kt_trace_file_header *fhdr,
	const struct ktrace_config_req *cfg, const struct ktrace_status_rsp *st,
	struct kt_maps_async *maps_bg, uint64_t target_big_mask) {
	*header_bound = 1;
	update_deferred_header(fhdr, cfg, st);
	if (target_big_mask && st->resolved_pid > 0)
		kt_pin_pid_threads_mask(st->resolved_pid, target_big_mask);
	kt_maps_async_start(maps_bg, st->resolved_pid);
	printf("attached pid=%d base=0x%llx entry=0x%llx\n",
		st->resolved_pid,
		(unsigned long long)st->resolved_base,
		(unsigned long long)st->resolved_entry_pc);
	fflush(stdout);
}

static int cmd_sym_init(void) {
	char sym_dir[KT_KSYM_MAX_PATH];
	int rc;

	rc = kt_symbols_default_dir(sym_dir, sizeof(sym_dir));
	if (rc != 0) {
		fprintf(stderr, "resolve sym dir failed: %d\n", rc);
		return 1;
	}
	rc = kt_symbols_init_system(sym_dir);
	if (rc != 0) {
		fprintf(stderr, "sym-init failed: %d\n", rc);
		return 1;
	}
	return 0;
}

static int cmd_trace(int argc, char **argv) {
	int32_t pid = 0;
	const char *pkg = NULL;
	uint32_t target_uid = 0;
	int has_uid = 0;
	int deferred = 0;
	int auto_launch = 0;
	int once_mode = 0;
	int no_follow = 0;
	int module_mode = 0;
	int no_snap = 0;
	int snap_raw = 0;
	int include_syms = 1;
	int pin_big = 0;
	uint32_t buf_mb = 128u;
	const char *so_name = NULL;
	const char *so_path = NULL;
	uint64_t entry_off = 0;
	int has_entry_off = 0;
	uint64_t entry_va = 0;
	int has_entry_va = 0;
	uint64_t max_steps = 0;
	uint32_t loop_limit = 500000u;
	uint32_t duration_sec = 0;
	const char *out_path = "trace.ktr";
	struct ktrace_va_range extra_ranges[KTRACE_MAX_RANGES];
	uint32_t extra_count = 0;
	int arg_idx = 2;

	if (argc < 4) {
		print_usage(argv[0]);
		return 1;
	}

	if (strcmp(argv[2], "--pkg") == 0) {
		if (argc < 5) {
			print_usage(argv[0]);
			return 1;
		}
		pkg = argv[3];
		so_name = argv[4];
		deferred = 1;
		arg_idx = 5;
	} else if (strcmp(argv[2], "--uid") == 0) {
		if (argc < 5) {
			print_usage(argv[0]);
			return 1;
		}
		target_uid = (uint32_t)strtoul(argv[3], NULL, 10);
		has_uid = 1;
		so_name = argv[4];
		deferred = 1;
		arg_idx = 5;
	} else {
		pid = (int32_t)strtol(argv[2], NULL, 10);
		so_name = argv[3];
		arg_idx = 4;
	}

	for (int i = arg_idx; i < argc; i++) {
		if (strcmp(argv[i], "--entry") == 0 && i + 1 < argc) {
			if (parse_hex_u64(argv[++i], &entry_off) != 0) {
				fprintf(stderr, "invalid --entry hex offset: %s\n", argv[i]);
				return 1;
			}
			has_entry_off = 1;
		} else if (strcmp(argv[i], "--entry-va") == 0 && i + 1 < argc) {
			if (parse_hex_u64(argv[++i], &entry_va) != 0) {
				fprintf(stderr, "invalid --entry-va hex address: %s\n", argv[i]);
				return 1;
			}
			has_entry_va = 1;
		} else if (strcmp(argv[i], "--so-path") == 0 && i + 1 < argc) {
			so_path = argv[++i];
		} else if (strcmp(argv[i], "--launch") == 0) {
			auto_launch = 1;
		} else if (strcmp(argv[i], "--once") == 0) {
			once_mode = 1;
		} else if (strcmp(argv[i], "--no-follow") == 0) {
			no_follow = 1;
		} else if (strcmp(argv[i], "--module") == 0) {
			module_mode = 1;
		} else if (strcmp(argv[i], "--no-snap") == 0) {
			no_snap = 1;
		} else if (strcmp(argv[i], "--snap-raw") == 0) {
			snap_raw = 1;
		} else if (strcmp(argv[i], "--no-syms") == 0) {
			include_syms = 0;
		} else if (strcmp(argv[i], "--pin-big") == 0) {
			pin_big = 1;
		} else if (strcmp(argv[i], "--buf-mb") == 0 && i + 1 < argc) {
			buf_mb = (uint32_t)strtoul(argv[++i], NULL, 10);
			if (buf_mb < 8u)
				buf_mb = 8u;
			if (buf_mb > 512u)
				buf_mb = 512u;
		} else if (strcmp(argv[i], "--range") == 0 && i + 1 < argc) {
			unsigned long long s = 0;
			unsigned long long e = 0;
			if (sscanf(argv[++i], "%llx-%llx", &s, &e) != 2 || e <= s) {
				fprintf(stderr, "invalid --range format\n");
				return 1;
			}
			if (extra_count < KTRACE_MAX_RANGES) {
				extra_ranges[extra_count].start = (uint64_t)s;
				extra_ranges[extra_count].end = (uint64_t)e;
				extra_count++;
			}
		} else if (strcmp(argv[i], "--max-steps") == 0 && i + 1 < argc) {
			max_steps = strtoull(argv[++i], NULL, 10);
		} else if (strcmp(argv[i], "--loop-limit") == 0 && i + 1 < argc) {
			loop_limit = (uint32_t)strtoul(argv[++i], NULL, 10);
		} else if (strcmp(argv[i], "--duration") == 0 && i + 1 < argc) {
			duration_sec = (uint32_t)strtoul(argv[++i], NULL, 10);
		} else if (strcmp(argv[i], "--out") == 0 && i + 1 < argc) {
			out_path = argv[++i];
		} else {
			fprintf(stderr, "unknown option: %s\n", argv[i]);
			return 1;
		}
	}

	if (no_follow && module_mode) {
		fprintf(stderr, "--no-follow conflicts with --module\n");
		return 1;
	}
	if (no_follow && !has_entry_off && !has_entry_va) {
		fprintf(stderr, "--no-follow requires --entry or --entry-va\n");
		return 1;
	}

	struct ktrace_config_req cfg;
	struct kt_trace_file_header fhdr;
	struct kt_elf_info elf_info;
	struct kt_maps_buf maps_snap;
	struct kt_maps_async maps_bg;
	int has_elf = 0;
	int rc;

	memset(&cfg, 0, sizeof(cfg));
	memset(&fhdr, 0, sizeof(fhdr));
	memset(&elf_info, 0, sizeof(elf_info));
	memset(&maps_snap, 0, sizeof(maps_snap));
	memset(&maps_bg, 0, sizeof(maps_bg));

	cfg.max_steps = max_steps;
	cfg.loop_limit = loop_limit;

	if (deferred) {
		uint64_t page_size = host_page_size();
		if (pkg) {
			rc = kt_resolve_pkg_uid(pkg, &target_uid);
			if (rc != 0) {
				fprintf(stderr, "resolve_pkg_uid(%s) failed: %d\n", pkg, rc);
				return 1;
			}
			has_uid = 1;
		}
		if (!has_uid) {
			fprintf(stderr, "missing target uid\n");
			return 1;
		}

		if (so_path) {
			rc = kt_resolve_file_so(so_path, so_name, page_size, &elf_info);
			if (rc != 0) {
				fprintf(stderr, "resolve_file_so(%s) failed: %d\n", so_path, rc);
				return 1;
			}
			has_elf = 1;
		} else if (pkg) {
			rc = kt_resolve_pkg_so(pkg, so_name, page_size, &elf_info);
			if (rc != 0) {
				fprintf(stderr, "resolve_pkg_so(%s, %s) failed: %d\n", pkg, so_name, rc);
				return 1;
			}
			has_elf = 1;
		}

		cfg.cfg_flags = KTRACE_CFG_DEFERRED_MMAP;
		cfg.target_uid = target_uid;

		if (has_elf) {
			cfg.cfg_flags |= KTRACE_CFG_MATCH_FILE_OFF;
			cfg.match_file_off = elf_info.trigger_file_off;
			cfg.match_seg_vaddr = elf_info.trigger_seg_vaddr;
			snprintf(cfg.match_name, sizeof(cfg.match_name), "%s", elf_info.match_name);
			for (uint32_t i = 0; i < elf_info.range_count; i++)
				add_range(&cfg, elf_info.rel_ranges[i].start, elf_info.rel_ranges[i].end);
		} else {
			snprintf(cfg.match_name, sizeof(cfg.match_name), "%s", base_name_of(so_name));
		}

		if (has_entry_off)
			cfg.deferred_entry_off = entry_off;
	} else {
		struct kt_module_maps maps;
		rc = kt_resolve_module_maps(pid, so_name, &maps);
		if (rc != 0) {
			fprintf(stderr, "resolve_module_maps(%d, %s) failed: %d\n", pid, so_name, rc);
			return 1;
		}

		cfg.target_pid = pid;
		if (has_entry_va)
			cfg.entry_pc = entry_va;
		else if (has_entry_off)
			cfg.entry_pc = maps.base_addr + entry_off;

		for (uint32_t i = 0; i < maps.range_count; i++)
			add_range(&cfg, maps.exec_ranges[i].start, maps.exec_ranges[i].end);
		for (uint32_t i = 0; i < extra_count; i++)
			add_range(&cfg, extra_ranges[i].start, extra_ranges[i].end);

		if (cfg.entry_pc) {
			uint64_t target_va = 0;
			if (kt_probe_trampoline_target(pid, cfg.entry_pc, &target_va) == 0 &&
			    !range_contains(&cfg, target_va)) {
				struct ktrace_va_range vma;
				if (kt_resolve_va_vma(pid, target_va, &vma) == 0 &&
				    add_range(&cfg, vma.start, vma.end) == 0) {
					printf("auto-added trampoline target vma: 0x%llx-0x%llx (target=0x%llx)\n",
						(unsigned long long)vma.start,
						(unsigned long long)vma.end,
						(unsigned long long)target_va);
				}
			}
		}

		fhdr.target_pid = pid;
		fhdr.module_base = maps.base_addr;
		fhdr.entry_pc = cfg.entry_pc;
		fhdr.range_count = cfg.range_count;
		for (uint32_t i = 0; i < cfg.range_count; i++)
			fhdr.ranges[i] = cfg.ranges[i];
		kt_capture_proc_maps(pid, &maps_snap);
	}

	if (once_mode)
		cfg.cfg_flags |= KTRACE_CFG_ONCE;
	if (no_follow)
		cfg.cfg_flags |= KTRACE_CFG_NO_FOLLOW;
	if (module_mode)
		cfg.cfg_flags |= KTRACE_CFG_MODULE_MODE;
	if (no_snap)
		cfg.cfg_flags |= KTRACE_CFG_NO_SNAP;
	if (snap_raw)
		cfg.cfg_flags |= KTRACE_CFG_SNAP_RAW;

	uint64_t target_big_mask = 0;
	if (pin_big) {
		struct kt_cpu_topo topo;
		if (kt_detect_cpu_topo(&topo) == 0)
			target_big_mask = topo.big_mask;
	}
	if (!deferred && target_big_mask && pid > 0)
		kt_pin_pid_threads_mask(pid, target_big_mask);

	setpriority(PRIO_PROCESS, 0, -20);

	const uint32_t drain_cap = 4u * 1024u * 1024u;
	uint32_t chunk_count = (buf_mb + 3u) / 4u;
	if (chunk_count < 4u)
		chunk_count = 4u;

	struct kt_async_writer writer;
	rc = kt_writer_open(&writer, out_path, drain_cap, chunk_count);
	if (rc != 0) {
		fprintf(stderr, "open %s failed: %d\n", out_path, rc);
		kt_maps_buf_free(&maps_snap);
		return 1;
	}

	fhdr.magic = KTRACE_FILE_MAGIC;
	fhdr.version = KTRACE_FILE_VERSION;
	snprintf(fhdr.module_name, sizeof(fhdr.module_name), "%s", base_name_of(so_name));

	if (kt_writer_write_header(&writer, &fhdr, sizeof(fhdr)) != 0) {
		fprintf(stderr, "write header failed\n");
		kt_writer_finish(&writer, NULL, 0);
		kt_maps_buf_free(&maps_snap);
		return 1;
	}

	if (deferred && auto_launch && pkg)
		kt_force_stop_pkg(pkg);

	rc = kt_client_configure(&cfg);
	if (rc != 0) {
		fprintf(stderr, "configure failed: %d\n", rc);
		kt_writer_finish(&writer, NULL, 0);
		kt_maps_buf_free(&maps_snap);
		return 1;
	}

	rc = kt_client_start();
	if (rc != 0) {
		fprintf(stderr, "start failed: %d\n", rc);
		kt_writer_finish(&writer, NULL, 0);
		kt_maps_buf_free(&maps_snap);
		return 1;
	}

	signal(SIGINT, on_signal);
	signal(SIGTERM, on_signal);

	if (deferred) {
		printf("armed deferred uid=%u match=%s file_off=0x%llx seg_va=0x%llx entry_off=0x%llx ranges=%u once=%d buf=%uMB -> %s\n",
			cfg.target_uid, cfg.match_name,
			(unsigned long long)cfg.match_file_off,
			(unsigned long long)cfg.match_seg_vaddr,
			(unsigned long long)cfg.deferred_entry_off,
			cfg.range_count,
			once_mode,
			chunk_count * 4u,
			out_path);
		fflush(stdout);
		if (auto_launch && pkg)
			kt_launch_pkg(pkg);
	} else {
		printf("tracing pid=%d module=%s base=0x%llx ranges=%u entry=0x%llx once=%d buf=%uMB -> %s\n",
			pid, so_name,
			(unsigned long long)fhdr.module_base,
			cfg.range_count,
			(unsigned long long)cfg.entry_pc,
			once_mode,
			chunk_count * 4u,
			out_path);
		fflush(stdout);
	}

	uint32_t cur_idx = 0;
	uint8_t *cur_buf = kt_writer_acquire(&writer, &cur_idx);
	if (!cur_buf) {
		kt_client_stop();
		kt_writer_finish(&writer, NULL, 0);
		kt_maps_buf_free(&maps_snap);
		return 1;
	}

	const uint32_t flush_thresh = drain_cap - (1024u * 1024u);
	uint32_t cur_filled = 0;
	uint64_t total_bytes = 0;
	uint64_t total_dropped = 0;
	uint64_t start_sec = monotonic_sec();
	uint64_t last_active_ms = 0;
	uint64_t max_gap_ms = 0;
	uint32_t idle_polls = 0;
	uint32_t flush_idle = 0;
	int header_bound = !deferred;
	int drop_logged = 0;

	while (!g_stop_signal && cur_buf) {
		uint32_t written = 0;
		uint32_t dropped = 0;
		uint32_t req_space = drain_cap - cur_filled;
		rc = kt_client_drain(cur_buf + cur_filled, req_space, &written, &dropped);
		if (written > 0 || dropped > 0) {
			uint64_t now_ms = monotonic_ms();
			uint64_t gap_ms = last_active_ms ? (now_ms - last_active_ms) : 0;
			if (gap_ms > max_gap_ms)
				max_gap_ms = gap_ms;
			last_active_ms = now_ms;
			if (dropped > 0) {
				total_dropped += dropped;
				if (!drop_logged) {
					drop_logged = 1;
					printf("warn: drop started elapsed=%llus bytes=%llu delta=%u gap=%llums\n",
						(unsigned long long)(monotonic_sec() - start_sec),
						(unsigned long long)total_bytes,
						dropped,
						(unsigned long long)gap_ms);
					fflush(stdout);
				}
			}
		}
		if (rc == 0 && written > 0) {
			if (!header_bound) {
				struct ktrace_status_rsp st;
				if (kt_client_status(&st) == 0 && st.resolved_pid > 0)
					on_deferred_attach(&header_bound, &fhdr, &cfg, &st, &maps_bg,
						target_big_mask);
			}
			cur_filled += written;
			total_bytes += written;
			idle_polls = 0;
			flush_idle = 0;
			if (cur_filled >= flush_thresh) {
				kt_writer_commit(&writer, cur_idx, cur_filled);
				cur_filled = 0;
				cur_buf = kt_writer_acquire(&writer, &cur_idx);
				if (!cur_buf)
					break;
			}
		}

		if (duration_sec > 0 && monotonic_sec() - start_sec >= duration_sec)
			break;

		if (written == 0) {
			if (cur_filled > 0) {
				flush_idle++;
				if (flush_idle >= 25u) {
					kt_writer_commit(&writer, cur_idx, cur_filled);
					cur_filled = 0;
					flush_idle = 0;
					cur_buf = kt_writer_acquire(&writer, &cur_idx);
					if (!cur_buf)
						break;
				}
			}
			idle_polls++;
			if (idle_polls >= 25u) {
				struct ktrace_status_rsp st;
				idle_polls = 0;
				if (kt_client_status(&st) == 0) {
					if (!header_bound && st.resolved_pid > 0)
						on_deferred_attach(&header_bound, &fhdr, &cfg, &st, &maps_bg,
							target_big_mask);
					if (!st.running)
						break;
				}
			}
			usleep(200);
		} else if (rc == 0 && written < 256u * 1024u && written + 4096u < req_space) {
			usleep(500);
		}
	}

	kt_client_stop();

	for (int flush = 0; flush < 64 && cur_buf; flush++) {
		uint32_t written = 0;
		uint32_t dropped = 0;
		if (kt_client_drain(cur_buf + cur_filled, drain_cap - cur_filled,
			&written, &dropped) != 0 || written == 0)
			break;
		cur_filled += written;
		total_bytes += written;
		total_dropped += dropped;
		if (cur_filled >= flush_thresh) {
			kt_writer_commit(&writer, cur_idx, cur_filled);
			cur_filled = 0;
			cur_buf = kt_writer_acquire(&writer, &cur_idx);
		}
	}

	if (cur_buf) {
		if (cur_filled > 0)
			kt_writer_commit(&writer, cur_idx, cur_filled);
		else
			kt_writer_recycle(&writer, cur_idx);
	}

	struct ktrace_status_rsp final_st;
	memset(&final_st, 0, sizeof(final_st));
	kt_client_status(&final_st);

	const void *hdr_update = NULL;
	size_t hdr_update_len = 0;
	if (deferred && final_st.resolved_pid > 0) {
		if (!header_bound) {
			printf("attached pid=%d base=0x%llx entry=0x%llx\n",
				final_st.resolved_pid,
				(unsigned long long)final_st.resolved_base,
				(unsigned long long)final_st.resolved_entry_pc);
		}
		update_deferred_header(&fhdr, &cfg, &final_st);
		hdr_update = &fhdr;
		hdr_update_len = sizeof(fhdr);
	}

	int32_t final_pid = deferred ? final_st.resolved_pid : pid;
	if (final_pid > 0)
		kt_capture_proc_maps(final_pid, &maps_snap);
	kt_maps_async_join(&maps_bg, &maps_snap);

	int io_rc = kt_writer_finish(&writer, hdr_update, hdr_update_len);
	if (io_rc != 0)
		fprintf(stderr, "writer io error: %d\n", io_rc);

	uint64_t dropped_total = final_st.dropped_records > total_dropped ?
		final_st.dropped_records : total_dropped;
	uint64_t dropped_snap = final_st.dropped_snap;
	uint64_t dropped_insn = dropped_total >= dropped_snap ?
		dropped_total - dropped_snap : 0;

	struct kt_trailer_stats tstats;
	memset(&tstats, 0, sizeof(tstats));
	if (io_rc == 0) {
		struct kt_trailer_meta meta;
		char sym_dir[KT_KSYM_MAX_PATH];

		memset(&meta, 0, sizeof(meta));
		meta.cntfrq = kt_read_cntfrq();
		meta.total_steps = final_st.total_steps;
		meta.dropped_records = dropped_total;
		meta.atomic_skips = final_st.atomic_skips;
		meta.ext_skips = final_st.ext_skips;
		meta.cfg_flags = cfg.cfg_flags;

		sym_dir[0] = '\0';
		if (include_syms)
			kt_symbols_default_dir(sym_dir, sizeof(sym_dir));

		int tr_rc = kt_trailer_append(out_path, &fhdr, &meta,
			&maps_snap, sym_dir, include_syms, &tstats);
		if (tr_rc != 0)
			fprintf(stderr, "trailer append failed: %d\n", tr_rc);
	}
	kt_maps_buf_free(&maps_snap);

	printf("stopped: bytes=%llu steps=%llu dropped=%llu(insn=%llu snap=%llu) atomic_skips=%llu ext_skips=%llu peak_buf=%uMB alloc_buf=%uMB max_gap=%llums maps=%zuB syms=%u(%zuB)\n",
		(unsigned long long)total_bytes,
		(unsigned long long)final_st.total_steps,
		(unsigned long long)dropped_total,
		(unsigned long long)dropped_insn,
		(unsigned long long)dropped_snap,
		(unsigned long long)final_st.atomic_skips,
		(unsigned long long)final_st.ext_skips,
		writer.peak_queued * 4u,
		writer.allocated_chunks * 4u,
		(unsigned long long)max_gap_ms,
		tstats.maps_bytes,
		tstats.sym_libs,
		tstats.syms_bytes);

	return 0;
}

int main(int argc, char **argv) {
	if (argc < 2) {
		print_usage(argv[0]);
		return 1;
	}

	if (strcmp(argv[1], "ping") == 0) {
		int rc = kt_client_ping();
		if (rc != 0) {
			fprintf(stderr, "ping failed: %d\n", rc);
			return 1;
		}
		printf("pong\n");
		return 0;
	}

	if (strcmp(argv[1], "status") == 0) {
		struct ktrace_status_rsp rsp;
		int rc = kt_client_status(&rsp);
		if (rc != 0) {
			fprintf(stderr, "status failed: %d\n", rc);
			return 1;
		}
		uint64_t dropped_insn = rsp.dropped_records >= rsp.dropped_snap ?
			rsp.dropped_records - rsp.dropped_snap : 0;
		printf("running=%u waiting_mmap=%u pid=%d base=0x%llx entry=0x%llx active_threads=%u total_steps=%llu dropped=%llu(insn=%llu snap=%llu) atomic_skips=%llu ext_skips=%llu kver=0x%x btf=%u\n",
			rsp.running,
			rsp.waiting_mmap,
			rsp.resolved_pid,
			(unsigned long long)rsp.resolved_base,
			(unsigned long long)rsp.resolved_entry_pc,
			rsp.active_threads,
			(unsigned long long)rsp.total_steps,
			(unsigned long long)rsp.dropped_records,
			(unsigned long long)dropped_insn,
			(unsigned long long)rsp.dropped_snap,
			(unsigned long long)rsp.atomic_skips,
			(unsigned long long)rsp.ext_skips,
			rsp.kernel_version,
			rsp.btf_ready);
		return 0;
	}

	if (strcmp(argv[1], "stop") == 0) {
		int rc = kt_client_stop();
		if (rc != 0) {
			fprintf(stderr, "stop failed: %d\n", rc);
			return 1;
		}
		printf("stopped\n");
		return 0;
	}

	if (strcmp(argv[1], "unload-prep") == 0) {
		int rc = kt_client_prepare_unload();
		if (rc != 0) {
			fprintf(stderr, "prepare_unload failed: %d\n", rc);
			return 1;
		}
		printf("prepared for unload\n");
		return 0;
	}

	if (strcmp(argv[1], "sym-init") == 0)
		return cmd_sym_init();

	if (strcmp(argv[1], "trace") == 0)
		return cmd_trace(argc, argv);

	print_usage(argv[0]);
	return 1;
}

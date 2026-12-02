#include "client.h"
#include "decoder.h"
#include "resolve.h"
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

#ifdef KTRACE_BENCH_DRAIN_AB
static long long drain_thread_cpu_ns(void) {
	struct timespec ts;
	if (clock_gettime(CLOCK_THREAD_CPUTIME_ID, &ts) != 0)
		return -1;
	return (long long)ts.tv_sec * 1000000000LL + ts.tv_nsec;
}
#endif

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

static void print_usage(const char *prog) {
	fprintf(stderr,
		"Usage:\n"
		"  %s ping\n"
		"  %s status\n"
		"  %s stop\n"
		"  %s unload-prep\n"
		"  %s trace <pid> <so_name> [--entry <hex_off|sym|init|init_array[N]>] [--entry-va <hex_va>]\n"
		"        [--so-path <path>] [--range <start_hex>-<end_hex>] [--once] [--buf-mb <MB>]\n"
		"        [--max-steps <N>] [--loop-limit <N>] [--duration <sec>] [--out <file.ktr>] [--decode <file.txt>] [--full-regs]\n"
		"  %s trace --pkg <package> <so_name> [--entry <hex_off|sym|init|init_array[N]>] [--launch] [--once]\n"
		"        [--so-path <path>] [--buf-mb <MB>] [--max-steps <N>] [--loop-limit <N>] [--duration <sec>]\n"
		"        [--out <file.ktr>] [--decode <file.txt>] [--full-regs]\n"
		"  %s trace --uid <uid> <so_name> [--so-path <path>] [--entry <hex_off|sym|init|init_array[N]>] [--once]\n"
		"        [--buf-mb <MB>] [--max-steps <N>] [--loop-limit <N>] [--duration <sec>] [--out <file.ktr>] [--decode <file.txt>]\n"
		"  %s decode <input.ktr> [output.txt] [--full-regs]\n",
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

static int cmd_trace(int argc, char **argv) {
	int32_t pid = 0;
	const char *pkg = NULL;
	uint32_t target_uid = 0;
	int has_uid = 0;
	int deferred = 0;
	int auto_launch = 0;
	int once_mode = 0;
	uint32_t buf_mb = 128u;
	const char *so_name = NULL;
	const char *so_path = NULL;
	const char *entry_spec = NULL;
	uint64_t entry_va = 0;
	int has_entry_va = 0;
	uint64_t max_steps = 0;
	uint32_t loop_limit = 500000u;
	uint32_t duration_sec = 0;
	const char *out_path = "trace.ktr";
	const char *decode_path = NULL;
	int full_regs = 0;
	struct ktrace_va_range extra_ranges[KTRACE_MAX_RANGES];
	uint32_t extra_count = 0;
	int arg_idx = 2;

	if (argc < 4) {
		print_usage(argv[0]);
		return 1;
	}

#ifdef KTRACE_BENCH_DRAIN_AB
	const char *mode = getenv("KTRACE_BENCH_DRAIN_MODE");
	if (!mode || (strcmp(mode, "A") != 0 && strcmp(mode, "B") != 0)) {
		fprintf(stderr, "benchmark trace requires KTRACE_BENCH_DRAIN_MODE=A or B\n");
		return 1;
	}
	const int delay_small = mode[0] == 'B';
#endif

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
			entry_spec = argv[++i];
		} else if (strcmp(argv[i], "--entry-va") == 0 && i + 1 < argc) {
			entry_va = strtoull(argv[++i], NULL, 16);
			has_entry_va = 1;
		} else if (strcmp(argv[i], "--so-path") == 0 && i + 1 < argc) {
			so_path = argv[++i];
		} else if (strcmp(argv[i], "--launch") == 0) {
			auto_launch = 1;
		} else if (strcmp(argv[i], "--once") == 0) {
			once_mode = 1;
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
		} else if (strcmp(argv[i], "--decode") == 0 && i + 1 < argc) {
			decode_path = argv[++i];
		} else if (strcmp(argv[i], "--full-regs") == 0) {
			full_regs = 1;
		} else {
			fprintf(stderr, "unknown option: %s\n", argv[i]);
			return 1;
		}
	}

	struct ktrace_config_req cfg;
	struct kt_trace_file_header fhdr;
	struct kt_elf_info elf_info;
	int has_elf = 0;
	int rc;

	memset(&cfg, 0, sizeof(cfg));
	memset(&fhdr, 0, sizeof(fhdr));
	memset(&elf_info, 0, sizeof(elf_info));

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

		if (entry_spec) {
			uint64_t entry_off = 0;
			rc = kt_resolve_elf_entry(has_elf ? &elf_info : NULL, entry_spec, &entry_off);
			if (rc != 0) {
				fprintf(stderr, "resolve entry '%s' failed: %d\n", entry_spec, rc);
				return 1;
			}
			cfg.deferred_entry_off = entry_off;
		}
	} else {
		struct kt_module_maps maps;
		rc = kt_resolve_module_maps(pid, so_name, &maps);
		if (rc != 0) {
			fprintf(stderr, "resolve_module_maps(%d, %s) failed: %d\n", pid, so_name, rc);
			return 1;
		}

		if (so_path && kt_resolve_file_so(so_path, so_name, host_page_size(), &elf_info) == 0)
			has_elf = 1;

		cfg.target_pid = pid;
		if (has_entry_va) {
			cfg.entry_pc = entry_va;
		} else if (entry_spec) {
			uint64_t entry_off = 0;
			rc = kt_resolve_elf_entry(has_elf ? &elf_info : NULL, entry_spec, &entry_off);
			if (rc != 0) {
				fprintf(stderr, "resolve entry '%s' failed: %d\n", entry_spec, rc);
				return 1;
			}
			cfg.entry_pc = maps.base_addr + entry_off;
		}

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
	}

	if (once_mode)
		cfg.cfg_flags |= KTRACE_CFG_ONCE;

	const uint32_t drain_cap = 2u * 1024u * 1024u;
	uint32_t chunk_count = (buf_mb + 1u) / 2u;
	if (chunk_count < 4u)
		chunk_count = 4u;

	struct kt_async_writer writer;
	rc = kt_writer_open(&writer, out_path, drain_cap, chunk_count);
	if (rc != 0) {
		fprintf(stderr, "open %s failed: %d\n", out_path, rc);
		return 1;
	}

	fhdr.magic = KTRACE_FILE_MAGIC;
	fhdr.version = KTRACE_FILE_VERSION;
	snprintf(fhdr.module_name, sizeof(fhdr.module_name), "%s", base_name_of(so_name));

	if (kt_writer_write_header(&writer, &fhdr, sizeof(fhdr)) != 0) {
		fprintf(stderr, "write header failed\n");
		kt_writer_finish(&writer, NULL, 0);
		return 1;
	}

	if (deferred && auto_launch && pkg)
		kt_force_stop_pkg(pkg);

	rc = kt_client_configure(&cfg);
	if (rc != 0) {
		fprintf(stderr, "configure failed: %d\n", rc);
		kt_writer_finish(&writer, NULL, 0);
		return 1;
	}

	rc = kt_client_start();
	if (rc != 0) {
		fprintf(stderr, "start failed: %d\n", rc);
		kt_writer_finish(&writer, NULL, 0);
		return 1;
	}

	setpriority(PRIO_PROCESS, 0, -10);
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
			chunk_count * 2u,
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
			chunk_count * 2u,
			out_path);
		fflush(stdout);
	}

	uint32_t cur_idx = 0;
	uint8_t *cur_buf = kt_writer_acquire(&writer, &cur_idx);
	if (!cur_buf) {
		kt_client_stop();
		kt_writer_finish(&writer, NULL, 0);
		return 1;
	}

	const uint32_t flush_thresh = drain_cap - (256u * 1024u);
	uint32_t cur_filled = 0;
	uint64_t total_bytes = 0;
	uint64_t total_dropped = 0;
	uint64_t start_sec = monotonic_sec();
	uint32_t idle_polls = 0;
	uint32_t flush_idle = 0;
	int header_bound = !deferred;

#ifdef KTRACE_BENCH_DRAIN_AB
	const uint32_t small_limit = 256u * 1024u;
	unsigned long long empty = 0, small = 0, large = 0, errors = 0, sleeps = 0;
	long long cpu_start = drain_thread_cpu_ns();
#endif
	while (!g_stop_signal && cur_buf) {
		uint32_t written = 0;
		uint32_t dropped = 0;
		rc = kt_client_drain(cur_buf + cur_filled, drain_cap - cur_filled,
			&written, &dropped);
		total_dropped += dropped;
#ifdef KTRACE_BENCH_DRAIN_AB
		if (rc != 0)
			errors++;
		else if (written == 0)
			empty++;
		else if (written < small_limit)
			small++;
		else
			large++;
#endif
		if (rc == 0 && written > 0) {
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
					if (!header_bound && st.resolved_pid > 0) {
						header_bound = 1;
						update_deferred_header(&fhdr, &cfg, &st);
						printf("attached pid=%d base=0x%llx entry=0x%llx\n",
							st.resolved_pid,
							(unsigned long long)st.resolved_base,
							(unsigned long long)st.resolved_entry_pc);
						fflush(stdout);
					}
					if (!st.running)
						break;
				}
			}
			usleep(200);
		}
#ifdef KTRACE_BENCH_DRAIN_AB
		else if (delay_small && rc == 0 && written < small_limit) {
			sleeps++;
			usleep(500);
		}
#elif defined(KTRACE_RELEASE_CANDIDATE)
		else if (rc == 0 && written < 256u * 1024u) {
			usleep(500);
		}
#endif
	}

#ifdef KTRACE_BENCH_DRAIN_AB
	long long cpu_end = drain_thread_cpu_ns();
	uint64_t active_bytes = total_bytes;
#endif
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

	int io_rc = kt_writer_finish(&writer, hdr_update, hdr_update_len);
	if (io_rc != 0)
		fprintf(stderr, "writer io error: %d\n", io_rc);

#ifdef KTRACE_BENCH_DRAIN_AB
	printf("drain-ab pid=%d mode=%c empty=%llu small=%llu large=%llu errors=%llu sleeps=%llu active_bytes=%llu cpu_ns=%lld\n",
		pid, mode[0], empty, small, large, errors, sleeps, (unsigned long long)active_bytes,
		cpu_start >= 0 && cpu_end >= cpu_start ? cpu_end - cpu_start : -1LL);
#endif
	printf("stopped: bytes=%llu steps=%llu dropped=%llu atomic_skips=%llu ext_skips=%llu peak_buf=%uMB\n",
		(unsigned long long)total_bytes,
		(unsigned long long)final_st.total_steps,
		(unsigned long long)total_dropped,
		(unsigned long long)final_st.atomic_skips,
		(unsigned long long)final_st.ext_skips,
		writer.peak_queued * 2u);

	if (decode_path) {
		FILE *out_fp = fopen(decode_path, "w");
		if (!out_fp) {
			fprintf(stderr, "open decode output %s failed\n", decode_path);
			return 1;
		}
		struct kt_decoder dec;
		size_t decoded = 0;
		kt_decoder_init(&dec);
		kt_decoder_set_full_regs(&dec, full_regs);
		rc = kt_decoder_decode_file(&dec, out_path, out_fp, &decoded);
		kt_decoder_free(&dec);
		fclose(out_fp);
		if (rc != 0) {
			fprintf(stderr, "decode failed: %d\n", rc);
			return 1;
		}
		printf("decoded %zu records -> %s\n", decoded, decode_path);
	}

	return 0;
}

static int cmd_decode(int argc, char **argv) {
	if (argc < 3) {
		print_usage(argv[0]);
		return 1;
	}

	const char *in_path = argv[2];
	const char *out_path = NULL;
	int full_regs = 0;

	for (int i = 3; i < argc; i++) {
		if (strcmp(argv[i], "--full-regs") == 0)
			full_regs = 1;
		else if (!out_path)
			out_path = argv[i];
	}

	FILE *out_fp = out_path ? fopen(out_path, "w") : stdout;
	if (!out_fp) {
		fprintf(stderr, "open %s failed\n", out_path);
		return 1;
	}

	struct kt_decoder dec;
	size_t decoded = 0;
	kt_decoder_init(&dec);
	kt_decoder_set_full_regs(&dec, full_regs);
	int rc = kt_decoder_decode_file(&dec, in_path, out_fp, &decoded);
	kt_decoder_free(&dec);
	if (out_path)
		fclose(out_fp);

	if (rc != 0) {
		fprintf(stderr, "decode %s failed: %d\n", in_path, rc);
		return 1;
	}
	if (out_path)
		printf("decoded %zu records -> %s\n", decoded, out_path);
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
		printf("running=%u waiting_mmap=%u pid=%d base=0x%llx entry=0x%llx active_threads=%u total_steps=%llu dropped=%llu atomic_skips=%llu ext_skips=%llu kver=0x%x btf=%u\n",
			rsp.running,
			rsp.waiting_mmap,
			rsp.resolved_pid,
			(unsigned long long)rsp.resolved_base,
			(unsigned long long)rsp.resolved_entry_pc,
			rsp.active_threads,
			(unsigned long long)rsp.total_steps,
			(unsigned long long)rsp.dropped_records,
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

	if (strcmp(argv[1], "trace") == 0)
		return cmd_trace(argc, argv);

	if (strcmp(argv[1], "decode") == 0)
		return cmd_decode(argc, argv);

	print_usage(argv[0]);
	return 1;
}

#include "session.h"
#include "client.h"
#include "resolve.h"

#include <errno.h>
#include <pthread.h>
#include <sched.h>
#include <signal.h>
#include <stdio.h>
#include <sys/resource.h>
#include <time.h>
#include <unistd.h>

static volatile sig_atomic_t stop_signal;
static volatile sig_atomic_t drain_signal;

static void on_signal(int sig) {
	if (sig == SIGUSR1)
		drain_signal = 1;
	else
		stop_signal = sig;
}

static uint64_t monotonic_ms(void) {
	struct timespec ts;

	clock_gettime(CLOCK_MONOTONIC, &ts);
	return (uint64_t)ts.tv_sec * 1000 + (uint64_t)ts.tv_nsec / 1000000;
}

static void print_start(const struct kt_session *s, const struct kt_options *o) {
	const struct ktrace_config_req *cfg = &s->cfg;

	if (o->flags & KTRACE_CFG_DEFERRED_MMAP) {
		printf("armed deferred uid=%u match=%s file_off=0x%llx seg_va=0x%llx entry_off=0x%llx ",
			cfg->target_uid, cfg->match_name,
			(unsigned long long)cfg->match_file_off,
			(unsigned long long)cfg->match_seg_vaddr,
			(unsigned long long)cfg->deferred_entry_off);
	} else {
		printf("tracing pid=%d module=%s base=0x%llx ", o->pid, o->so_name,
			(unsigned long long)s->header.module_base);
	}
	printf("ranges=%u entry=0x%llx once=%d count=%u lossless=%d buf=%uMB -> %s\n", cfg->range_count,
		(unsigned long long)cfg->entry_pc, !!(o->flags & KTRACE_CFG_ONCE),
		cfg->max_calls ? cfg->max_calls : ((o->flags & KTRACE_CFG_ONCE) ? 1u : 0u),
		!(o->flags & KTRACE_CFG_NO_LOSSLESS),
		s->output.writer.chunk_count * KT_CHUNK_MB, o->out_path);
	fflush(stdout);
}

static int poll_status(struct kt_session *s, int *running) {
	struct ktrace_status_rsp st;
	int rc = kt_client_status(&st);

	if (rc) {
		fprintf(stderr, "status failed: %d\n", rc);
		return rc;
	}
	if (!s->header.target_pid && st.resolved_pid > 0)
		kt_attached(s, &st, 0);
	*running = st.running;
	return 0;
}

static void boost_consumer_sched(void) {
	struct sched_param sp;

	sp.sched_priority = 1;
	(void)pthread_setschedparam(pthread_self(), SCHED_FIFO, &sp);
}

static void consume(struct kt_session *s, const struct kt_options *o) {
	struct kt_async_writer *writer = &s->output.writer;
	uint64_t start = monotonic_ms();
	uint64_t last = 0;
	uint32_t idx;
	uint32_t filled = 0;
	uint32_t idle = 0;
	uint32_t flushes = 0;
	uint8_t *buf = kt_writer_acquire(writer, &idx);
	int running = 1;
	int draining = 0;
	int stopped = 0;

	boost_consumer_sched();

	while (buf) {
		uint32_t written = 0;
		uint32_t dropped = 0;
		uint32_t space = KT_CHUNK_BYTES - filled;
		int rc;

		if (!stopped && !draining && drain_signal) {
			draining = 1;
			rc = kt_client_drain_stop();
			if (rc) {
				fprintf(stderr, "drain-stop failed: %d\n", rc);
				s->failed = 1;
			} else if (poll_status(s, &running)) {
				s->failed = 1;
				break;
			}
		}
		if (!stopped && (stop_signal || !running || s->failed ||
		    (o->duration_ms && monotonic_ms() - start >= o->duration_ms))) {
			if (stop_signal)
				s->flags |= KT_RESULT_SIGNAL;
			else if (running && !s->failed)
				s->flags |= KT_RESULT_DURATION;
			stopped = 1;
			rc = kt_client_stop();
			if (rc) {
				fprintf(stderr, "stop failed: %d\n", rc);
				s->failed = 1;
				break;
			}
		}
		rc = kt_client_drain(buf + filled, space, &written, &dropped);
		if (written > space) {
			rc = -EPROTO;
			written = 0;
		}
		if (!stopped && (written || dropped)) {
			uint64_t now = monotonic_ms();
			uint64_t gap = last ? now - last : 0;
			if (gap > s->max_gap_ms)
				s->max_gap_ms = gap;
			last = now;
			if (dropped && !s->dropped) {
				printf("warn: drop started elapsed=%llus bytes=%llu delta=%u gap=%llums\n",
					(unsigned long long)((now - start) / 1000),
					(unsigned long long)s->received, dropped, (unsigned long long)gap);
				fflush(stdout);
			}
		}
		s->dropped += dropped;
		s->received += written;
		filled += written;
		if (rc) {
			fprintf(stderr, "drain failed: %d (returned=%u)\n", rc, written);
			s->failed = 1;
			break;
		}
		if (stopped && !written)
			break;

		idle = written ? 0 : idle + 1;
		if (!stopped && ((written && !s->header.target_pid) || idle == 25)) {
			if (poll_status(s, &running)) {
				s->failed = 1;
				break;
			}
		}
		if (stopped && ++flushes == 64) {
			if (poll_status(s, &running) || running) {
				fprintf(stderr, "cannot verify stopped session\n");
				s->failed = 1;
				break;
			}
			flushes = 0;
		}
		if (filled >= KT_CHUNK_BYTES - 1024u * 1024u || (filled && idle == 25)) {
			kt_writer_commit(writer, idx, filled);
			filled = 0;
			buf = kt_writer_acquire(writer, &idx);
			if (!buf)
				break;
		}
		if (idle == 25)
			idle = 0;
		if (stopped)
			continue;
		if (!written)
			usleep(200);
		else if (written < 256u * 1024u && written + 4096u < space)
			usleep(500);
	}
	if (!buf) {
		fprintf(stderr, "writer buffer unavailable: %d\n", errno);
		s->failed = 1;
	}
	if (!stopped && kt_client_stop() != 0) {
		fprintf(stderr, "stop failed\n");
		s->failed = 1;
	}
	if (filled)
		kt_writer_commit(writer, idx, filled);
	else if (buf)
		kt_writer_recycle(writer, idx);
}

int kt_run(const struct kt_options *o) {
	struct kt_session s = {0};
	struct kt_cpu_topo topo;
	int rc;

	rc = kt_client_ping();
	if (rc) {
		fprintf(stderr, "ABI check failed: %d\n", rc);
		return 1;
	}
	if (kt_prepare(&s, o))
		return 1;
	stop_signal = 0;
	drain_signal = 0;
	signal(SIGINT, on_signal);
	signal(SIGTERM, on_signal);
	signal(SIGUSR1, on_signal);
	setpriority(PRIO_PROCESS, 0, -20);
	rc = kt_output_open(&s.output, o->out_path, &s.header, o->buf_mb);
	if (rc) {
		fprintf(stderr, "open %s failed: %d\n", o->out_path, rc);
		kt_maps_buf_free(&s.maps);
		return 1;
	}
	if (o->pin_big) {
		if (!kt_detect_cpu_topo(&topo))
			s.target_mask = topo.big_mask;
		else
			fprintf(stderr, "warning: CPU topology unavailable\n");
	}
	if (stop_signal)
		goto abort;
	if (o->auto_launch && kt_force_stop_pkg(o->pkg)) {
		fprintf(stderr, "package stop failed\n");
		goto abort;
	}
	rc = kt_client_configure(&s.cfg);
	if (rc) {
		fprintf(stderr, "configure failed: %d\n", rc);
		goto abort;
	}
	if (stop_signal)
		goto abort;
	rc = kt_client_start();
	if (rc) {
		fprintf(stderr, "start failed: %d\n", rc);
		goto abort;
	}
	if (o->pid && s.target_mask && kt_affinity_apply(&s.affinity, o->pid, s.target_mask))
		fprintf(stderr, "warning: could not apply all requested CPU masks\n");
	print_start(&s, o);
	if (o->auto_launch && kt_launch_pkg(o->pkg)) {
		fprintf(stderr, "package launch failed\n");
		s.failed = 1;
	}
	consume(&s, o);
	return kt_finish(&s, o);

abort:
	kt_output_abort(&s.output);
	kt_maps_buf_free(&s.maps);
	return 1;
}

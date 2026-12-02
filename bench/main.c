#include <errno.h>
#include <inttypes.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <time.h>
#include <unistd.h>

#include "fixture_code.h"

extern uint64_t ktrace_bench_sum(uint64_t iterations);
extern uint64_t ktrace_bench_ldp(uint64_t iterations);

static int parse_iterations(const char *arg, uint64_t *iterations) {
	char *end;
	if (*arg < '0' || *arg > '9')
		return -1;
	errno = 0;
	uintmax_t n = strtoumax(arg, &end, 10);
	if (errno || *end || n == 0 || n > UINT32_MAX)
		return -1;
	*iterations = n;
	return 0;
}

static volatile sig_atomic_t peer_done;

static void stop_peer(int sig) {
	(void)sig;
	peer_done = 1;
}

static int run_sched_peer(void) {
	const struct timespec interval = { .tv_nsec = 1000000 };
	struct sigaction action = { .sa_handler = stop_peer };
	sigemptyset(&action.sa_mask);
	if (sigaction(SIGTERM, &action, NULL))
		return 1;
	unsigned wakes = 0;
	while (!peer_done && wakes < 30000) {
		if (nanosleep(&interval, NULL) == 0) {
			if (++wakes == 1) {
				puts("peer_ready");
				fflush(stdout);
			}
		} else if (errno != EINTR) {
			return 1;
		}
	}
	printf("peer_wakes=%u\n", wakes);
	return peer_done ? 0 : 1;
}

int main(int argc, char **argv) {
	if (argc == 2 && strcmp(argv[1], "--sched-peer") == 0)
		return run_sched_peer();
	uint64_t iterations = 2000000;
	int wait_for_start = argc > 1 && strcmp(argv[1], "--wait") == 0;
	int first_arg = wait_for_start ? 2 : 1;
	int paired_loads = argc > first_arg && strcmp(argv[first_arg], "--ldp") == 0;
	if (paired_loads) {
		first_arg++;
		iterations = 1500000;
	}
	if (argc > first_arg + 1 ||
	    (argc == first_arg + 1 && parse_iterations(argv[first_arg], &iterations))) {
		fprintf(stderr, "Usage: %s [--wait] [--ldp] [iterations: 1..%" PRIu32 "]\n",
			argv[0], UINT32_MAX);
		return 2;
	}

	sigset_t start_set;
	if (wait_for_start) {
		sigemptyset(&start_set);
		sigaddset(&start_set, SIGUSR1);
		if (sigprocmask(SIG_BLOCK, &start_set, NULL) == -1) {
			perror("sigprocmask");
			return 1;
		}
	}

	uint64_t (*sample)(uint64_t) = paired_loads ? ktrace_bench_ldp : ktrace_bench_sum;
	if (sample(1000) != (paired_loads ? 77u : 500500u)) {
		fprintf(stderr, "warmup checksum mismatch\n");
		return 1;
	}
	uint64_t instructions = paired_loads ? 4 * iterations + 5 : 3 * iterations + 3;
	printf("ready pid=%ld entry_va=0x%" PRIxPTR " iterations=%" PRIu64
	       " expected_insns=%" PRIu64 "\n",
	       (long)getpid(), (uintptr_t)sample, iterations, instructions);
	const char *cache_trial = getenv("KTRACE_BENCH_INSNCACHE_AB");
	if (cache_trial && strcmp(cache_trial, "1") == 0) {
		size_t bytes = paired_loads ? sizeof(ldp_code) : sizeof(sum_code);
		printf("fixture_range=%" PRIxPTR "-%" PRIxPTR "\n", (uintptr_t)sample, (uintptr_t)sample + bytes);
	}
	fflush(stdout);
	if (wait_for_start) {
		int signo;
		int error = sigwait(&start_set, &signo);
		if (error) {
			fprintf(stderr, "sigwait: %s\n", strerror(error));
			return 1;
		}
	}

	const char *sched_trial = getenv("KTRACE_BENCH_SCHED_AB");
	int measure_switches = sched_trial && strcmp(sched_trial, "1") == 0;
	struct rusage before, after;
	if (measure_switches && getrusage(RUSAGE_SELF, &before) == -1) {
		perror("getrusage");
		return 1;
	}
	struct timespec start, end;
	if (clock_gettime(CLOCK_MONOTONIC, &start) == -1) {
		perror("clock_gettime");
		return 1;
	}
	uint64_t sum = sample(iterations);
	if (clock_gettime(CLOCK_MONOTONIC, &end) == -1) {
		perror("clock_gettime");
		return 1;
	}
	if (measure_switches) {
		if (getrusage(RUSAGE_SELF, &after) == -1) {
			perror("getrusage");
			return 1;
		}
		printf("target_switches voluntary=%ld involuntary=%ld\n",
			after.ru_nvcsw - before.ru_nvcsw, after.ru_nivcsw - before.ru_nivcsw);
	}
	uint64_t expected_sum = paired_loads ? 77 : iterations * (iterations + 1) / 2;
	if (sum != expected_sum) {
		fprintf(stderr, "checksum mismatch: got=%" PRIu64 " expected=%" PRIu64 "\n",
			sum, expected_sum);
		return 1;
	}
	int64_t elapsed = (int64_t)(end.tv_sec - start.tv_sec) * 1000000000 +
		(end.tv_nsec - start.tv_nsec);
	printf("result sum=%" PRIu64 " elapsed_ns=%" PRId64 " ns_per_insn=%.3f\n",
	       sum, elapsed, (double)elapsed / (double)instructions);
	return 0;
}

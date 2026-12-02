#include <errno.h>
#include <inttypes.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

extern uint64_t ktrace_bench_sum(uint64_t iterations);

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

int main(int argc, char **argv) {
	uint64_t iterations = 2000000;
	int wait_for_start = argc > 1 && strcmp(argv[1], "--wait") == 0;
	int first_arg = wait_for_start ? 2 : 1;
	if (argc > first_arg + 1 ||
	    (argc == first_arg + 1 && parse_iterations(argv[first_arg], &iterations))) {
		fprintf(stderr, "Usage: %s [--wait] [iterations: 1..%" PRIu32 "]\n",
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

	if (ktrace_bench_sum(1000) != 500500) {
		fprintf(stderr, "warmup checksum mismatch\n");
		return 1;
	}
	// Two setup instructions, three per iteration, and the final RET.
	uint64_t instructions = 3 * iterations + 3;
	printf("ready pid=%ld entry_va=0x%" PRIxPTR " iterations=%" PRIu64
	       " expected_insns=%" PRIu64 "\n",
	       (long)getpid(), (uintptr_t)&ktrace_bench_sum, iterations, instructions);
	fflush(stdout);
	if (wait_for_start) {
		int signo;
		int error = sigwait(&start_set, &signo);
		if (error) {
			fprintf(stderr, "sigwait: %s\n", strerror(error));
			return 1;
		}
	}

	struct timespec start, end;
	if (clock_gettime(CLOCK_MONOTONIC, &start) == -1) {
		perror("clock_gettime");
		return 1;
	}
	uint64_t sum = ktrace_bench_sum(iterations);
	if (clock_gettime(CLOCK_MONOTONIC, &end) == -1) {
		perror("clock_gettime");
		return 1;
	}
	uint64_t expected_sum = iterations * (iterations + 1) / 2;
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

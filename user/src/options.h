#ifndef KTRACE_OPTIONS_H
#define KTRACE_OPTIONS_H

#include <abi.h>

struct kt_options {
	const char *pkg;
	const char *so_name;
	const char *so_path;
	const char *out_path;
	int32_t pid;
	uint32_t uid;
	uint32_t flags;
	uint32_t buf_mb;
	uint32_t loop_limit;
	uint64_t duration_ms;
	uint64_t max_steps;
	uint64_t entry;
	int absolute;
	int has_entry;
	int auto_launch;
	int include_syms;
	int pin_big;
	uint32_t extra_count;
	struct ktrace_va_range extra_ranges[KTRACE_MAX_RANGES];
};

void kt_print_usage(const char *prog);
int kt_parse_options(int argc, char **argv, struct kt_options *o);

#endif

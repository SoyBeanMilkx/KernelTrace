#ifndef KTRACE_OPTIONS_H
#define KTRACE_OPTIONS_H

#include <abi.h>

#define KT_MAX_CUSTOM_SNAPS 16u
#define KT_SNAP_CAP_MIN 64u
#define KT_SNAP_CAP_MAX 65536u

struct kt_snap_spec {
	char lib_name[64];
	char sym_name[128];
	uint32_t max_bytes;
	uint8_t when;
	uint8_t ptr_reg;
	uint8_t len_reg;
	uint8_t mul_reg;
	uint32_t flags;
};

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
	uint32_t max_calls;
	uint32_t snap_cap;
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
	uint32_t snap_spec_count;
	struct kt_snap_spec snap_specs[KT_MAX_CUSTOM_SNAPS];
};

void kt_print_usage(const char *prog);
int kt_parse_options(int argc, char **argv, struct kt_options *o);

#endif

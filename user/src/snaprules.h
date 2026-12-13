#ifndef KTRACE_USER_SNAPRULES_H
#define KTRACE_USER_SNAPRULES_H

#include "options.h"
#include "symbols.h"

#include <abi.h>
#include <stddef.h>
#include <stdint.h>

#define KT_SNAP_CACHE_LIBS 8u

struct kt_snap_builtin {
	const char *lib_name;
	const char *sym_name;
	uint8_t when;
	uint8_t ptr_reg;
	uint8_t len_reg;
	uint8_t mul_reg;
	uint32_t flags;
};

struct kt_snap_lib_cache {
	char so_name[KT_KSYM_MAX_NAME];
	uint64_t base_va;
	uint8_t *blob;
	size_t blob_len;
	int tried;
};

int kt_snaprules_populate(struct ktrace_config_req *cfg,
	const struct kt_options *o, const char *maps_text);

#endif

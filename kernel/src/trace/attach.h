#ifndef KTRACE_ATTACH_H
#define KTRACE_ATTACH_H

#include <abi.h>

#define KT_PROT_READ 1u
#define KT_PROT_EXEC 4u

struct kt_mapping {
	uint64_t address;
	uint64_t length;
	uint64_t file_offset;
	uint32_t prot;
	uint32_t flags;
	int32_t fd;
};

struct kt_trace_target;

int attach_resolve(const struct ktrace_config_req *cfg, const struct kt_mapping *mapping,
	struct kt_trace_target *target);

#endif

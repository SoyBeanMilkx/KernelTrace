#ifndef KTRACE_USER_CLIENT_H
#define KTRACE_USER_CLIENT_H

#include <abi.h>
#include <stddef.h>
#include <stdint.h>

struct kt_module_maps {
	uint64_t base_addr;
	uint32_t range_count;
	struct ktrace_va_range exec_ranges[KTRACE_MAX_RANGES];
};

int kt_resolve_module_maps(int32_t pid, const char *so_name, struct kt_module_maps *out);
int kt_resolve_va_vma(int32_t pid, uint64_t va, struct ktrace_va_range *out);
int kt_probe_trampoline_target(int32_t pid, uint64_t entry_pc, uint64_t *target_out);

int kt_client_ping(void);
int kt_client_configure(const struct ktrace_config_req *cfg);
int kt_client_start(void);
int kt_client_stop(void);
int kt_client_drain_stop(void);
int kt_client_prepare_unload(void);
int kt_client_status(struct ktrace_status_rsp *out);
int kt_client_drain(uint8_t *buf, uint32_t buf_size,
	uint32_t *bytes_written, uint32_t *dropped);

#endif

#ifndef KTRACE_SESSION_H
#define KTRACE_SESSION_H

#include <abi.h>

enum kt_start_state {
	KT_START_IDLE,
	KT_START_RESETTING,
	KT_START_CANCELLED,
};

struct kt_trace_target {
	int32_t pid;
	uint32_t range_count;
	uint64_t base;
	uint64_t entry_pc;
	struct ktrace_va_range ranges[KTRACE_MAX_RANGES];
};

struct kt_mapping;

const struct kt_trace_target *session_target(int32_t tgid);
const struct ktrace_config_req *session_config(void);
int session_running(void);
int session_draining(void);
int session_waiting_mmap(void);
void session_finish(enum ktrace_stop_reason reason);
void session_on_mmap(const struct kt_mapping *mapping);

#endif

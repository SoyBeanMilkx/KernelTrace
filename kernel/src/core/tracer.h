#ifndef KTRACE_CORE_TRACER_H
#define KTRACE_CORE_TRACER_H

#include <abi.h>
#include <ktypes.h>

#define DBG_SPSR_SS (1ULL << 21)
#define KT_ATOMIC_SCAN_MAX 16u
#define KT_FULL_FRAME_INTERVAL 256u
#define KT_NR_MMAP 222
#define KT_PROT_EXEC 4u

enum kt_thread_state {
	KT_THR_FREE = 0,
	KT_THR_INITING = 1,
	KT_THR_STEPPING = 2,
	KT_THR_SKIP_EXT = 3,
	KT_THR_SKIP_ATOMIC = 4,
	KT_THR_SKIP_SVC = 5,
};

struct kt_thread_key {
	int32_t tid;
	uint32_t state;
};

struct kt_thread_slot {
	struct kt_thread_key key;
	uint64_t return_va;
	uint64_t atomic_exit_a;
	uint64_t atomic_exit_b;
	uint64_t step_count;
	uint64_t last_pc;
	uint32_t same_window_steps;
	uint16_t last_cpu;
	uint16_t has_prev_regs;
	uint64_t prev_regs[KTRACE_REG_COUNT];
};

int tracer_init(void);
void tracer_exit(void);

int tracer_configure(const struct ktrace_config_req *cfg);
int tracer_start(void);
int tracer_stop(void);
void tracer_prepare_unload(void);
void tracer_get_status(struct ktrace_status_rsp *out);

#endif

#ifndef KTRACE_ENGINE_H
#define KTRACE_ENGINE_H

#include <ktypes.h>

#include "kapi/kapi.h"
#include "record.h"
#include "snap.h"

#define DBG_SPSR_SS (1ULL << 21)
#define KT_MAX_SIGNUM 64u

enum kt_thread_state {
	KT_THR_FREE = 0,
	KT_THR_INITING = 1,
	KT_THR_STEPPING = 2,
	KT_THR_SKIP_EXT = 3,
	KT_THR_SKIP_ATOMIC = 4,
	KT_THR_SKIP_SVC = 5,
	KT_THR_SKIP_CALL = 6,
	KT_THR_CALL_REARM = 7,
	KT_THR_BP_REPLAY = 8,
};

enum kt_replay_kind {
	KT_REPLAY_NONE = 0,
	KT_REPLAY_STEP = 1,
	KT_REPLAY_SKIP = 2,
	KT_REPLAY_RETURN = 3,
	KT_REPLAY_ENTRY = 4,
	KT_REPLAY_LOOP = 5,
};

struct kt_bp_work {
	struct kt_callback_head work;
	uint32_t queued;
	uint16_t cpu;
};

struct kt_thread_slot {
	int32_t tid;
	uint32_t state;
	uint32_t invocation_id;
	uint32_t same_window_steps;
	uint64_t entry_lr;
	uint64_t entry_sp;
	uint64_t return_va;
	uint64_t return_sp;
	uint64_t atomic_exit_a;
	uint64_t atomic_exit_b;
	uint64_t replay_pc;
	uint32_t replay_prev_state;
	uint16_t replay_flags;
	uint16_t replay_kind;
	uint64_t step_count;
	uint64_t last_pc;
	struct kt_reg_history history;
	struct kt_snap_state snap;
};

struct pt_regs;
struct ktrace_status_rsp;

void engine_reset(void);
int engine_single_step(struct pt_regs *regs);
int engine_breakpoint(struct pt_regs *regs);
void engine_on_schedule(void);
void engine_arm_current(uint64_t entry_pc, int32_t tid);
void engine_begin_drain_stop(void);
void engine_wait_bp_idle(uint32_t max_wait_ms);
void engine_get_status(struct ktrace_status_rsp *out);
uint32_t engine_active_threads(void);
uint64_t engine_total_steps(void);

#endif

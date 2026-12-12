#include "engine.h"

#include <asm/current.h>
#include <asm/ptrace.h>
#include <linux/string.h>

#include "arch/hwbp.h"
#include "arch/insn.h"
#include "kapi/kapi.h"
#include "record.h"
#include "session.h"
#include "snap.h"

static struct kt_thread_slot g_threads[KTRACE_MAX_THREADS];
static uint64_t g_slot_failures;
static uint64_t g_loop_breaks;
static uint64_t g_total_steps;
static uint64_t g_atomic_skips;
static uint64_t g_ext_skips;
static uint32_t g_entry_claimed;
static uint32_t g_invocation_seq;

void engine_reset(void) {
	memset(g_threads, 0, sizeof(g_threads));
	__atomic_store_n(&g_total_steps, 0, __ATOMIC_RELEASE);
	__atomic_store_n(&g_slot_failures, 0, __ATOMIC_RELEASE);
	__atomic_store_n(&g_loop_breaks, 0, __ATOMIC_RELEASE);
	__atomic_store_n(&g_atomic_skips, 0, __ATOMIC_RELEASE);
	__atomic_store_n(&g_ext_skips, 0, __ATOMIC_RELEASE);
	__atomic_store_n(&g_entry_claimed, 0, __ATOMIC_RELEASE);
	__atomic_store_n(&g_invocation_seq, 0, __ATOMIC_RELEASE);
}

static int in_trace_ranges(const struct kt_trace_target *target, uint64_t pc) {
	uint32_t i;

	if (!target->range_count)
		return 1;
	for (i = 0; i < target->range_count && i < KTRACE_MAX_RANGES; i++) {
		if (pc >= target->ranges[i].start && pc < target->ranges[i].end)
			return 1;
	}
	return 0;
}

static int is_func_mode(const struct ktrace_config_req *cfg,
	const struct kt_trace_target *target) {
	return target->entry_pc != 0 && !(cfg->cfg_flags & KTRACE_CFG_MODULE_MODE);
}

static int func_returned(const struct kt_thread_slot *slot, const struct pt_regs *regs) {
	return slot->entry_lr != 0 && regs->pc == slot->entry_lr && regs->sp >= slot->entry_sp;
}

static struct kt_thread_slot *find_thread_slot(int32_t tid) {
	uint32_t i;

	for (i = 0; i < KTRACE_MAX_THREADS; i++) {
		uint32_t st = __atomic_load_n(&g_threads[i].state, __ATOMIC_ACQUIRE);
		if (st >= KT_THR_STEPPING && __atomic_load_n(&g_threads[i].tid, __ATOMIC_RELAXED) == tid)
			return &g_threads[i];
	}
	return 0;
}

static struct kt_thread_slot *acquire_thread_slot(int32_t tid) {
	struct kt_thread_slot *slot = find_thread_slot(tid);
	uint32_t i;

	if (slot)
		return slot;

	for (i = 0; i < KTRACE_MAX_THREADS; i++) {
		uint32_t expected = KT_THR_FREE;
		if (__atomic_compare_exchange_n(&g_threads[i].state, &expected,
			KT_THR_INITING, 0, __ATOMIC_ACQ_REL, __ATOMIC_RELAXED)) {
			struct kt_thread_slot *claimed = &g_threads[i];

			__atomic_store_n(&claimed->tid, tid, __ATOMIC_RELAXED);
			claimed->invocation_id = 0;
			claimed->entry_lr = 0;
			claimed->entry_sp = 0;
			claimed->return_va = 0;
			claimed->return_sp = 0;
			claimed->atomic_exit_a = 0;
			claimed->atomic_exit_b = 0;
			claimed->step_count = 0;
			claimed->last_pc = 0;
			claimed->same_window_steps = 0;
			claimed->history.has_prev_regs = 0;
			snap_reset(&claimed->snap);
			__atomic_store_n(&claimed->state, KT_THR_STEPPING, __ATOMIC_RELEASE);
			return claimed;
		}
	}
	__atomic_add_fetch(&g_slot_failures, 1, __ATOMIC_RELAXED);
	return 0;
}

static void release_thread_slot(struct kt_thread_slot *slot) {
	if (!slot)
		return;
	__atomic_store_n(&slot->tid, 0, __ATOMIC_RELAXED);
	slot->invocation_id = 0;
	slot->entry_lr = 0;
	slot->entry_sp = 0;
	slot->return_va = 0;
	slot->return_sp = 0;
	slot->atomic_exit_a = 0;
	slot->atomic_exit_b = 0;
	snap_reset(&slot->snap);
	__atomic_store_n(&slot->state, KT_THR_FREE, __ATOMIC_RELEASE);
}

static void disarm_current_thread(struct task_struct *task, struct pt_regs *regs,
	struct kt_thread_slot *slot) {
	kapi_disable_single_step(task);
	hwbp_clear_all_current();
	if (regs)
		regs->pstate &= ~DBG_SPSR_SS;
	release_thread_slot(slot);
}

static uint32_t count_active_threads(void) {
	uint32_t i;
	uint32_t active = 0;

	for (i = 0; i < KTRACE_MAX_THREADS; i++) {
		if (__atomic_load_n(&g_threads[i].state, __ATOMIC_ACQUIRE) != KT_THR_FREE)
			active++;
	}
	return active;
}

static void finish_or_rearm_thread(struct task_struct *task, struct pt_regs *regs,
	struct kt_thread_slot *slot, uint64_t entry_pc, enum ktrace_stop_reason reason) {
	disarm_current_thread(task, regs, slot);
	if (session_config()->cfg_flags & KTRACE_CFG_ONCE) {
		if (count_active_threads() == 0)
			session_finish(reason);
	} else if (entry_pc) {
		hwbp_set_current(KT_HWBP_SLOT_MAIN, entry_pc);
	}
}

static void finish_func_return(struct task_struct *task, struct pt_regs *regs,
	struct kt_thread_slot *slot, const struct kt_trace_target *target, uint32_t insn) {
	record_emit(&slot->history, slot->tid, slot->invocation_id, slot->step_count,
		regs, insn, KTRACE_REC_FUNC_RETURN, 1);
	finish_or_rearm_thread(task, regs, slot, target->entry_pc, KTRACE_STOP_RETURN);
}

static int try_skip_signal(struct task_struct *task, struct pt_regs *regs,
	struct kt_thread_slot *slot, const struct kt_trace_target *target) {
	uint64_t uctx = regs->regs[2];
	uint64_t saved_sp = 0;
	uint64_t saved_pc = 0;

	if (!regs->regs[0] || regs->regs[0] > KT_MAX_SIGNUM)
		return 0;
	if (!uctx || (uctx & 7ULL))
		return 0;
	if (kapi_read_user_u64_nofault(uctx + KT_ARM64_UC_SP_OFF, &saved_sp) != 0)
		return 0;
	if (!saved_sp || (saved_sp & 15ULL))
		return 0;
	if (slot->entry_sp && saved_sp > slot->entry_sp)
		return 0;
	if (kapi_read_user_u64_nofault(uctx + KT_ARM64_UC_PC_OFF, &saved_pc) != 0)
		return 0;
	if (!saved_pc || (saved_pc & 3ULL))
		return 0;
	if (!in_trace_ranges(target, saved_pc) && saved_pc != slot->entry_lr)
		return 0;
	if (hwbp_set_current(KT_HWBP_SLOT_MAIN, saved_pc) != 0)
		return 0;

	slot->return_va = saved_pc;
	slot->return_sp = 0;
	__atomic_store_n(&slot->state, KT_THR_SKIP_EXT, __ATOMIC_RELEASE);
	kapi_disable_single_step(task);
	regs->pstate &= ~DBG_SPSR_SS;
	__atomic_add_fetch(&g_ext_skips, 1, __ATOMIC_RELAXED);
	return 1;
}

static void arm_after_record(struct task_struct *task, struct pt_regs *regs,
	struct kt_thread_slot *slot, const struct ktrace_config_req *cfg,
	uint32_t insn, int enable_ss, int emitted) {
	if ((cfg->cfg_flags & KTRACE_CFG_NO_FOLLOW) && arm64_is_call(insn)) {
		uint64_t next_pc = regs->pc + 4u;
		if (hwbp_set_current(KT_HWBP_SLOT_MAIN, next_pc) == 0) {
			if (emitted)
				snap_ext_enter(&slot->snap, slot->tid, slot->invocation_id,
					slot->step_count, arm64_indirect_call_target(insn, regs->regs),
					regs, cfg->cfg_flags);
			else
				slot->snap.ext_arg_count = 0;
			slot->return_va = next_pc;
			slot->return_sp = regs->sp;
			__atomic_store_n(&slot->state, KT_THR_SKIP_CALL, __ATOMIC_RELEASE);
			kapi_disable_single_step(task);
			regs->pstate &= ~DBG_SPSR_SS;
			__atomic_add_fetch(&g_ext_skips, 1, __ATOMIC_RELAXED);
			return;
		}
	}

	if (arm64_is_svc(insn)) {
		uint64_t next_pc = regs->pc + 4u;
		if (hwbp_set_current(KT_HWBP_SLOT_MAIN, next_pc) == 0) {
			if (emitted)
				snap_svc_enter(&slot->snap, slot->tid, slot->invocation_id,
					slot->step_count, regs, cfg->cfg_flags);
			else
				slot->snap.svc_nr = 0;
			slot->return_va = next_pc;
			slot->return_sp = 0;
			__atomic_store_n(&slot->state, KT_THR_SKIP_SVC, __ATOMIC_RELEASE);
			kapi_disable_single_step(task);
			regs->pstate &= ~DBG_SPSR_SS;
			return;
		}
	}

	if (arm64_is_load_exclusive(insn)) {
		uint64_t exit_a = 0;
		uint64_t exit_b = 0;
		if (arm64_scan_atomic_exits(regs->pc, &exit_a, &exit_b) == 0 &&
		    hwbp_set_current(KT_HWBP_SLOT_ATOMIC_A, exit_a) == 0) {
			slot->atomic_exit_a = exit_a;
			slot->atomic_exit_b = 0;
			if (exit_b && hwbp_set_current(KT_HWBP_SLOT_ATOMIC_B, exit_b) == 0)
				slot->atomic_exit_b = exit_b;
			__atomic_store_n(&slot->state, KT_THR_SKIP_ATOMIC, __ATOMIC_RELEASE);
			kapi_disable_single_step(task);
			regs->pstate &= ~DBG_SPSR_SS;
			__atomic_add_fetch(&g_atomic_skips, 1, __ATOMIC_RELAXED);
			return;
		}
	}

	if (enable_ss) {
		__atomic_store_n(&slot->state, KT_THR_STEPPING, __ATOMIC_RELEASE);
		kapi_enable_single_step(task);
	}
	regs->pstate |= DBG_SPSR_SS;
}

static void emit_skip_exit_snap(struct kt_thread_slot *slot,
	const struct pt_regs *regs, const struct ktrace_config_req *cfg,
	uint32_t prev_state) {
	if (prev_state == KT_THR_SKIP_SVC)
		snap_svc_exit(&slot->snap, slot->tid, slot->invocation_id, slot->step_count,
			regs, cfg->cfg_flags);
	else if (prev_state == KT_THR_SKIP_EXT || prev_state == KT_THR_SKIP_CALL)
		snap_ext_exit(&slot->snap, slot->tid, slot->invocation_id, slot->step_count,
			regs, cfg->cfg_flags);
}

static void resume_after_skip(struct task_struct *task, struct pt_regs *regs,
	struct kt_thread_slot *slot, const struct kt_trace_target *target,
	const struct ktrace_config_req *cfg, uint16_t rec_flags, int enable_ss,
	uint32_t prev_state) {
	uint32_t insn = 0;
	uint64_t steps;

	kapi_read_user_u32_nofault(regs->pc, &insn);
	if (func_returned(slot, regs)) {
		if (record_emit(&slot->history, slot->tid, slot->invocation_id, slot->step_count,
			regs, insn, KTRACE_REC_FUNC_RETURN, 1) == 0)
			emit_skip_exit_snap(slot, regs, cfg, prev_state);
		finish_or_rearm_thread(task, regs, slot, target->entry_pc, KTRACE_STOP_RETURN);
		return;
	}

	steps = __atomic_add_fetch(&g_total_steps, 1, __ATOMIC_RELAXED);
	if (cfg->max_steps && steps > cfg->max_steps) {
		__atomic_sub_fetch(&g_total_steps, 1, __ATOMIC_RELAXED);
		session_finish(KTRACE_STOP_LIMIT);
		disarm_current_thread(task, regs, slot);
		return;
	}

	slot->last_pc = regs->pc;
	slot->same_window_steps = 0;
	slot->step_count++;
	if (record_emit(&slot->history, slot->tid, slot->invocation_id, slot->step_count,
		regs, insn, rec_flags, 1) == 0) {
		emit_skip_exit_snap(slot, regs, cfg, prev_state);
		arm_after_record(task, regs, slot, cfg, insn, enable_ss, 1);
	} else {
		slot->snap.svc_nr = 0;
		slot->snap.ext_arg_count = 0;
		arm_after_record(task, regs, slot, cfg, insn, enable_ss, 0);
	}
}

int engine_single_step(struct pt_regs *regs) {
	struct task_struct *task;
	struct kt_thread_slot *slot;
	const struct kt_trace_target *target;
	int32_t tid;
	uint32_t insn = 0;
	uint32_t st;
	const struct ktrace_config_req *cfg;
	uint64_t steps;
	uint64_t diff;

	if (!regs || !user_mode(regs))
		return 0;

	task = current;
	target = session_target(kapi_task_tgid(task));
	if (!target)
		return 0;

	tid = kapi_task_pid(task);
	slot = find_thread_slot(tid);

	if (!session_running()) {
		if (slot) {
			disarm_current_thread(task, regs, slot);
			return 1;
		}
		return 0;
	}

	if (!slot) {
		slot = acquire_thread_slot(tid);
		if (!slot) {
			kapi_disable_single_step(task);
			regs->pstate &= ~DBG_SPSR_SS;
			return 1;
		}
	}

	cfg = session_config();
	st = __atomic_load_n(&slot->state, __ATOMIC_ACQUIRE);

	if (st == KT_THR_CALL_REARM) {
		if (regs->pc == slot->return_va && regs->sp >= slot->return_sp) {
			slot->return_va = 0;
			slot->return_sp = 0;
			__atomic_store_n(&slot->state, KT_THR_STEPPING, __ATOMIC_RELEASE);
			resume_after_skip(task, regs, slot, target, cfg,
				KTRACE_REC_CALL_RETURN, 0, KT_THR_SKIP_CALL);
			return 1;
		}
		if (func_returned(slot, regs)) {
			kapi_read_user_u32_nofault(regs->pc, &insn);
			finish_func_return(task, regs, slot, target, insn);
			return 1;
		}
		if (hwbp_set_current(KT_HWBP_SLOT_MAIN, slot->return_va) == 0) {
			__atomic_store_n(&slot->state, KT_THR_SKIP_CALL, __ATOMIC_RELEASE);
			kapi_disable_single_step(task);
			regs->pstate &= ~DBG_SPSR_SS;
		} else {
			finish_or_rearm_thread(task, regs, slot, target->entry_pc, KTRACE_STOP_ERROR);
		}
		return 1;
	}

	kapi_read_user_u32_nofault(regs->pc, &insn);

	if (func_returned(slot, regs)) {
		finish_func_return(task, regs, slot, target, insn);
		return 1;
	}

	steps = __atomic_add_fetch(&g_total_steps, 1, __ATOMIC_RELAXED);
	if (cfg->max_steps && steps > cfg->max_steps) {
		__atomic_sub_fetch(&g_total_steps, 1, __ATOMIC_RELAXED);
		session_finish(KTRACE_STOP_LIMIT);
		disarm_current_thread(task, regs, slot);
		return 1;
	}

	if (cfg->loop_limit) {
		diff = regs->pc >= slot->last_pc ?
			regs->pc - slot->last_pc : slot->last_pc - regs->pc;
		if (diff <= 64u) {
			slot->same_window_steps++;
			if (slot->same_window_steps >= cfg->loop_limit) {
				__atomic_add_fetch(&g_loop_breaks, 1, __ATOMIC_RELAXED);
				record_emit(&slot->history, slot->tid, slot->invocation_id,
					slot->step_count, regs, insn, KTRACE_REC_LOOP_BREAK, 1);
				finish_or_rearm_thread(task, regs, slot, target->entry_pc, KTRACE_STOP_LOOP);
				return 1;
			}
		} else {
			slot->same_window_steps = 0;
		}
	}

	slot->last_pc = regs->pc;
	slot->step_count++;

	if (target->range_count && !in_trace_ranges(target, regs->pc)) {
		uint64_t lr;

		if (slot->entry_sp && regs->sp > slot->entry_sp) {
			finish_or_rearm_thread(task, regs, slot, target->entry_pc, KTRACE_STOP_RANGE);
			return 1;
		}
		lr = regs->regs[30];
		if (in_trace_ranges(target, lr) && hwbp_set_current(KT_HWBP_SLOT_MAIN, lr) == 0) {
			if (slot->history.has_prev_regs)
				snap_ext_enter(&slot->snap, slot->tid, slot->invocation_id,
					slot->step_count, regs->pc, regs, cfg->cfg_flags);
			else
				slot->snap.ext_arg_count = 0;
			slot->return_va = lr;
			slot->return_sp = 0;
			__atomic_store_n(&slot->state, KT_THR_SKIP_EXT, __ATOMIC_RELEASE);
			kapi_disable_single_step(task);
			regs->pstate &= ~DBG_SPSR_SS;
			__atomic_add_fetch(&g_ext_skips, 1, __ATOMIC_RELAXED);
		} else if (!try_skip_signal(task, regs, slot, target)) {
			finish_or_rearm_thread(task, regs, slot, target->entry_pc, KTRACE_STOP_RANGE);
		}
		return 1;
	}

	arm_after_record(task, regs, slot, cfg, insn, 0,
		record_emit(&slot->history, slot->tid, slot->invocation_id, slot->step_count,
			regs, insn, 0, 0) == 0);
	return 1;
}

int engine_breakpoint(struct pt_regs *regs) {
	struct task_struct *task;
	struct kt_thread_slot *slot;
	const struct kt_trace_target *target;
	const struct ktrace_config_req *cfg;
	int32_t tid;
	uint64_t pc;
	uint32_t insn = 0;
	uint32_t st;

	if (!regs || !user_mode(regs))
		return 0;

	task = current;
	target = session_target(kapi_task_tgid(task));
	if (!target)
		return 0;

	tid = kapi_task_pid(task);
	pc = regs->pc;
	slot = find_thread_slot(tid);

	if (!session_running()) {
		if (slot || (target->entry_pc && pc == target->entry_pc)) {
			disarm_current_thread(task, regs, slot);
			return 1;
		}
		return 0;
	}

	cfg = session_config();

	if (slot) {
		st = __atomic_load_n(&slot->state, __ATOMIC_ACQUIRE);
		if (st == KT_THR_SKIP_ATOMIC &&
		    (pc == slot->atomic_exit_a ||
		     (slot->atomic_exit_b && pc == slot->atomic_exit_b))) {
			hwbp_clear_current(KT_HWBP_SLOT_ATOMIC_A);
			hwbp_clear_current(KT_HWBP_SLOT_ATOMIC_B);
			slot->atomic_exit_a = 0;
			slot->atomic_exit_b = 0;
			resume_after_skip(task, regs, slot, target, cfg,
				KTRACE_REC_ATOMIC_SKIP, 1, KT_THR_SKIP_ATOMIC);
			return 1;
		}

		if (st == KT_THR_SKIP_CALL && pc == slot->return_va) {
			if (slot->return_sp && regs->sp < slot->return_sp) {
				hwbp_clear_current(KT_HWBP_SLOT_MAIN);
				__atomic_store_n(&slot->state, KT_THR_CALL_REARM, __ATOMIC_RELEASE);
				kapi_enable_single_step(task);
				regs->pstate |= DBG_SPSR_SS;
				return 1;
			}
			hwbp_clear_current(KT_HWBP_SLOT_MAIN);
			slot->return_va = 0;
			slot->return_sp = 0;
			resume_after_skip(task, regs, slot, target, cfg,
				KTRACE_REC_CALL_RETURN, 1, KT_THR_SKIP_CALL);
			return 1;
		}

		if ((st == KT_THR_SKIP_EXT || st == KT_THR_SKIP_SVC) && pc == slot->return_va) {
			uint16_t rec_flags = (st == KT_THR_SKIP_EXT) ?
				KTRACE_REC_EXT_RETURN : KTRACE_REC_FULL_REGS;
			hwbp_clear_current(KT_HWBP_SLOT_MAIN);
			slot->return_va = 0;
			slot->return_sp = 0;
			resume_after_skip(task, regs, slot, target, cfg, rec_flags, 1, st);
			return 1;
		}
	}

	if (target->entry_pc && pc == target->entry_pc) {
		if (cfg->cfg_flags & KTRACE_CFG_ONCE) {
			uint32_t expected = 0;
			if (!__atomic_compare_exchange_n(&g_entry_claimed, &expected, 1u, 0,
				__ATOMIC_ACQ_REL, __ATOMIC_RELAXED)) {
				hwbp_clear_current(KT_HWBP_SLOT_MAIN);
				return 1;
			}
		}
		hwbp_clear_current(KT_HWBP_SLOT_MAIN);
		slot = acquire_thread_slot(tid);
		if (!slot) {
			if (cfg->cfg_flags & KTRACE_CFG_ONCE)
				__atomic_store_n(&g_entry_claimed, 0u, __ATOMIC_RELEASE);
			return 1;
		}
		slot->invocation_id = __atomic_add_fetch(&g_invocation_seq, 1u, __ATOMIC_RELAXED);
		if (is_func_mode(cfg, target)) {
			slot->entry_lr = regs->regs[30];
			slot->entry_sp = regs->sp;
		}
		slot->last_pc = pc;
		slot->same_window_steps = 0;
		kapi_read_user_u32_nofault(pc, &insn);
		__atomic_add_fetch(&g_total_steps, 1, __ATOMIC_RELAXED);
		arm_after_record(task, regs, slot, cfg, insn, 1,
			record_emit(&slot->history, slot->tid, slot->invocation_id, slot->step_count,
				regs, insn, KTRACE_REC_FULL_REGS, 1) == 0);
		return 1;
	}

	return 0;
}

void engine_on_schedule(void) {
	struct task_struct *cur;
	struct kt_thread_slot *slot;
	const struct kt_trace_target *target;
	int32_t tid;
	uint32_t st;

	hwbp_clear_if_armed_current();

	cur = current;
	if (!cur)
		return;

	target = session_target(kapi_task_tgid(cur));
	if (!target)
		return;

	tid = kapi_task_pid(cur);
	slot = find_thread_slot(tid);

	if (!session_running()) {
		if (slot) {
			kapi_disable_single_step(cur);
			release_thread_slot(slot);
		}
		return;
	}

	if (slot) {
		st = __atomic_load_n(&slot->state, __ATOMIC_ACQUIRE);
		if ((st == KT_THR_SKIP_EXT || st == KT_THR_SKIP_SVC || st == KT_THR_SKIP_CALL) &&
		    slot->return_va) {
			hwbp_set_current(KT_HWBP_SLOT_MAIN, slot->return_va);
		} else if (st == KT_THR_SKIP_ATOMIC && slot->atomic_exit_a) {
			hwbp_set_current(KT_HWBP_SLOT_ATOMIC_A, slot->atomic_exit_a);
			if (slot->atomic_exit_b)
				hwbp_set_current(KT_HWBP_SLOT_ATOMIC_B, slot->atomic_exit_b);
		}
		return;
	}

	if ((session_config()->cfg_flags & KTRACE_CFG_ONCE) &&
	    __atomic_load_n(&g_entry_claimed, __ATOMIC_ACQUIRE))
		return;

	engine_arm_current(target->entry_pc, tid);
}

void engine_arm_current(uint64_t entry_pc, int32_t tid) {
	if (entry_pc)
		hwbp_set_current(KT_HWBP_SLOT_MAIN, entry_pc);
	else if (acquire_thread_slot(tid))
		kapi_enable_single_step(current);
}

uint64_t engine_total_steps(void) {
	return __atomic_load_n(&g_total_steps, __ATOMIC_RELAXED);
}

void engine_get_status(struct ktrace_status_rsp *out) {
	out->active_threads = count_active_threads();
	out->total_steps = engine_total_steps();
	out->slot_failures = __atomic_load_n(&g_slot_failures, __ATOMIC_RELAXED);
	out->loop_breaks = __atomic_load_n(&g_loop_breaks, __ATOMIC_RELAXED);
	out->atomic_skips = __atomic_load_n(&g_atomic_skips, __ATOMIC_RELAXED);
	out->ext_skips = __atomic_load_n(&g_ext_skips, __ATOMIC_RELAXED);
}

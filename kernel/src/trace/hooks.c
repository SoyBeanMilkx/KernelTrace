#include "hooks.h"

#include <asm/current.h>
#include <hook.h>
#include <linux/errno.h>
#include <log.h>
#include <syscall.h>

#include "attach.h"
#include "engine.h"
#include "kapi/kapi.h"
#include "session.h"

static uint64_t g_hook_state;
static uint32_t g_hooks_installed;
static int g_mmap_hooked;
static int g_mmap_is_fp;

static int hook_gate_enter(void) {
	uint64_t state = __atomic_fetch_add(&g_hook_state, 1u, __ATOMIC_ACQUIRE);

	while (state & KT_HOOKS_RESETTING) {
		kapi_cpu_relax();
		state = __atomic_load_n(&g_hook_state, __ATOMIC_ACQUIRE);
	}
	return !(state & KT_HOOKS_CLOSED);
}

static void hook_gate_leave(void) {
	__atomic_sub_fetch(&g_hook_state, 1u, __ATOMIC_RELEASE);
}

int hooks_support_mmap(void) {
	return g_mmap_hooked;
}

int hooks_try_pause(void) {
	uint64_t idle = 0;
	return __atomic_compare_exchange_n(&g_hook_state, &idle, KT_HOOKS_RESETTING,
		0, __ATOMIC_ACQ_REL, __ATOMIC_RELAXED);
}

void hooks_resume(void) {
	__atomic_fetch_and(&g_hook_state, ~KT_HOOKS_RESETTING, __ATOMIC_RELEASE);
}

static void single_step_before(hook_fargs3_t *args, void *udata) {
	(void)udata;
	if (hook_gate_enter() && engine_single_step((struct pt_regs *)args->arg2)) {
		args->skip_origin = 1;
		args->ret = 0;
	}
	hook_gate_leave();
}

static void breakpoint_before(hook_fargs3_t *args, void *udata) {
	(void)udata;
	if (hook_gate_enter() && engine_breakpoint((struct pt_regs *)args->arg2)) {
		args->skip_origin = 1;
		args->ret = 0;
	}
	hook_gate_leave();
}

static void switch_to_after(hook_fargs2_t *args, void *udata) {
	(void)args;
	(void)udata;
	if (hook_gate_enter())
		engine_on_schedule();
	hook_gate_leave();
}

static void schedule_tail_after(hook_fargs1_t *args, void *udata) {
	(void)args;
	(void)udata;
	if (hook_gate_enter())
		engine_on_schedule();
	hook_gate_leave();
}

static void mmap_after(hook_fargs6_t *args, void *udata) {
	(void)udata;
	if (hook_gate_enter() && session_running() &&
	    (session_waiting_mmap() || session_target(kapi_task_tgid(current)))) {
		struct kt_mapping mapping = {
			.address = args->ret,
			.length = syscall_argn(args, 1),
			.prot = (uint32_t)syscall_argn(args, 2),
			.flags = (uint32_t)syscall_argn(args, 3),
			.fd = (int32_t)syscall_argn(args, 4),
			.file_offset = syscall_argn(args, 5),
		};
		session_on_mmap(&mapping);
	}
	hook_gate_leave();
}

int hooks_install(void) {
	const struct kt_kapi_ctx *kapi = kapi_get();
	hook_err_t err;

	g_hooks_installed = 0;
	g_mmap_hooked = 0;
	g_mmap_is_fp = 0;
	__atomic_store_n(&g_hook_state, 0u, __ATOMIC_RELEASE);

	if (!kapi || !kapi->ready)
		return -EINVAL;

	err = hook_wrap(kapi->syms.single_step_handler, 3,
		single_step_before, 0, 0);
	if (err) {
		loge("hook single_step_handler failed: %d\n", err);
		return (int)err;
	}
	g_hooks_installed |= 1u << 0;

	err = hook_wrap(kapi->syms.breakpoint_handler, 3,
		breakpoint_before, 0, 0);
	if (err) {
		loge("hook breakpoint_handler failed: %d\n", err);
		hooks_uninstall();
		return (int)err;
	}
	g_hooks_installed |= 1u << 1;

	err = hook_wrap(kapi->syms.switch_to, 2,
		0, switch_to_after, 0);
	if (err) {
		loge("hook __switch_to failed: %d\n", err);
		hooks_uninstall();
		return (int)err;
	}
	g_hooks_installed |= 1u << 2;

	if (kapi->syms.schedule_tail) {
		err = hook_wrap(kapi->syms.schedule_tail, 1,
			0, schedule_tail_after, 0);
		if (!err)
			g_hooks_installed |= 1u << 3;
	}

	err = fp_hook_syscalln(KT_NR_MMAP, 6, 0, mmap_after, 0);
	if (!err) {
		g_mmap_hooked = 1;
		g_mmap_is_fp = 1;
	} else {
		err = inline_hook_syscalln(KT_NR_MMAP, 6, 0, mmap_after, 0);
		if (!err) {
			g_mmap_hooked = 1;
			g_mmap_is_fp = 0;
		} else {
			logw("hook mmap syscall failed: %d\n", err);
		}
	}

	return 0;
}

void hooks_uninstall(void) {
	const struct kt_kapi_ctx *kapi = kapi_get();

	__atomic_fetch_or(&g_hook_state, KT_HOOKS_CLOSED, __ATOMIC_ACQ_REL);

	if (g_mmap_hooked) {
		if (g_mmap_is_fp) {
			fp_unhook_syscalln(KT_NR_MMAP, 0, mmap_after);
		} else {
			uintptr_t addr = syscalln_name_addr(KT_NR_MMAP, 0);
			if (addr)
				hook_unwrap_remove((void *)addr, 0, mmap_after, 0);
		}
		g_mmap_hooked = 0;
		g_mmap_is_fp = 0;
	}

	if (kapi) {
		if ((g_hooks_installed & (1u << 3)) && kapi->syms.schedule_tail)
			hook_unwrap_remove(kapi->syms.schedule_tail, 0, schedule_tail_after, 0);
		if ((g_hooks_installed & (1u << 2)) && kapi->syms.switch_to)
			hook_unwrap_remove(kapi->syms.switch_to, 0, switch_to_after, 0);
		if ((g_hooks_installed & (1u << 1)) && kapi->syms.breakpoint_handler)
			hook_unwrap_remove(kapi->syms.breakpoint_handler,
				breakpoint_before, 0, 0);
		if ((g_hooks_installed & (1u << 0)) && kapi->syms.single_step_handler)
			hook_unwrap_remove(kapi->syms.single_step_handler,
				single_step_before, 0, 0);
	}
	g_hooks_installed = 0;

	kapi_sync_rcu();

	while (__atomic_load_n(&g_hook_state, __ATOMIC_ACQUIRE) != KT_HOOKS_CLOSED)
		kapi_sync_rcu();
}

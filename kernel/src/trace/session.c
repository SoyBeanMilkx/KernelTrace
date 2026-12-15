#include "tracer.h"
#include "session.h"

#include <asm/current.h>
#include <linux/errno.h>
#include <linux/string.h>
#include <log.h>

#include "arch/hwbp.h"
#include "attach.h"
#include "engine.h"
#include "hooks.h"
#include "kapi/kapi.h"
#include "ring.h"
#include "snap.h"

static struct kt_spinlock g_session_lock;
static struct ktrace_config_req g_saved_cfg;
static struct ktrace_config_req g_run_cfg;
static struct kt_trace_target g_target;
static uint32_t g_running;
static uint32_t g_draining;
static uint32_t g_stop_reason;
static uint32_t g_waiting_mmap;
static uint32_t g_stops_in_progress;
static enum kt_start_state g_start_state;

const struct kt_trace_target *session_target(int32_t tgid) {
	if (tgid <= 0 || tgid != __atomic_load_n(&g_target.pid, __ATOMIC_ACQUIRE))
		return 0;
	return &g_target;
}

const struct ktrace_config_req *session_config(void) {
	return &g_run_cfg;
}

int session_running(void) {
	return __atomic_load_n(&g_running, __ATOMIC_ACQUIRE);
}

int session_draining(void) {
	return __atomic_load_n(&g_draining, __ATOMIC_ACQUIRE);
}

int session_waiting_mmap(void) {
	return __atomic_load_n(&g_waiting_mmap, __ATOMIC_ACQUIRE);
}

static void set_stop_reason(enum ktrace_stop_reason reason) {
	uint32_t unset = KTRACE_STOP_UNKNOWN;

	__atomic_compare_exchange_n(&g_stop_reason, &unset, reason, 0, __ATOMIC_RELEASE, __ATOMIC_RELAXED);
}

void session_finish(enum ktrace_stop_reason reason) {
	set_stop_reason(reason);
	__atomic_store_n(&g_running, 0u, __ATOMIC_RELEASE);
}

void session_on_mmap(const struct kt_mapping *mapping) {
	struct kt_trace_target target;
	unsigned long flags;

	if (!session_waiting_mmap()) {
		if (session_running() && session_target(kapi_task_tgid(current)))
			snap_prefault_mmap(mapping, session_config());
		return;
	}
	if (!attach_resolve(&g_run_cfg, mapping, &target))
		return;

	flags = kapi_spin_lock_irqsave(&g_session_lock);
	if (!session_waiting_mmap() || !session_running() || session_draining()) {
		kapi_spin_unlock_irqrestore(&g_session_lock, flags);
		return;
	}
	g_target.base = target.base;
	g_target.entry_pc = target.entry_pc;
	g_target.range_count = target.range_count;
	memcpy(g_target.ranges, target.ranges, target.range_count * sizeof(target.ranges[0]));
	__atomic_store_n(&g_target.pid, target.pid, __ATOMIC_RELEASE);
	__atomic_store_n(&g_waiting_mmap, 0u, __ATOMIC_RELEASE);
	engine_arm_current(target.entry_pc, kapi_task_pid(current));
	kapi_spin_unlock_irqrestore(&g_session_lock, flags);

	logi("mmap auto-attach pid=%d file=%s base=0x%llx entry=0x%llx ranges=%u\n",
		target.pid, g_run_cfg.match_name, (unsigned long long)target.base,
		(unsigned long long)target.entry_pc, target.range_count);
}

int tracer_init(void) {
	kapi_spin_init(&g_session_lock);
	memset(&g_saved_cfg, 0, sizeof(g_saved_cfg));
	memset(&g_run_cfg, 0, sizeof(g_run_cfg));
	memset(&g_target, 0, sizeof(g_target));
	g_running = 0;
	g_draining = 0;
	g_waiting_mmap = 0;
	g_stops_in_progress = 0;
	g_start_state = KT_START_IDLE;
	engine_reset();
	return hooks_install();
}

void tracer_exit(void) {
	tracer_stop();
	hooks_uninstall();
	engine_wait_bp_idle(0u);
	kapi_sync_rcu();
}

static int validate_config(const struct ktrace_config_req *cfg) {
	uint32_t i;

	if (cfg->cfg_flags & KTRACE_CFG_DEFERRED_MMAP) {
		if (!hooks_support_mmap())
			return -ENOSYS;
		if (!cfg->match_name[0])
			return -EINVAL;
	} else if (cfg->target_pid <= 0) {
		return -EINVAL;
	}
	if ((cfg->cfg_flags & KTRACE_CFG_NO_FOLLOW) &&
	    (cfg->cfg_flags & KTRACE_CFG_MODULE_MODE))
		return -EINVAL;
	if (cfg->max_calls) {
		if (cfg->cfg_flags & KTRACE_CFG_MODULE_MODE)
			return -EINVAL;
		if ((cfg->cfg_flags & KTRACE_CFG_DEFERRED_MMAP) ? !cfg->deferred_entry_off : !cfg->entry_pc)
			return -EINVAL;
	}
	for (i = 0; i < cfg->range_count; i++) {
		if (cfg->ranges[i].end <= cfg->ranges[i].start)
			return -EINVAL;
	}
	if (cfg->snap_rule_count > KTRACE_MAX_SNAP_RULES)
		return -EINVAL;
	for (i = 0; i < cfg->snap_rule_count; i++) {
		const struct ktrace_snap_rule *r = &cfg->snap_rules[i];
		if (!r->target_va || !r->when)
			return -EINVAL;
		if (r->ptr_reg >= 8u || r->len_reg >= 8u || r->mul_reg >= 8u)
			return -EINVAL;
	}
	return 0;
}

int tracer_configure(const struct ktrace_config_req *cfg) {
	unsigned long flags;
	int rc;

	if (!cfg || cfg->range_count > KTRACE_MAX_RANGES)
		return -EINVAL;
	flags = kapi_spin_lock_irqsave(&g_session_lock);
	if (session_running() || g_start_state != KT_START_IDLE) {
		rc = -EBUSY;
	} else {
		rc = validate_config(cfg);
		if (!rc) {
			memcpy(&g_saved_cfg, cfg, sizeof(g_saved_cfg));
			g_saved_cfg.match_name[KTRACE_MAX_MATCH_NAME - 1u] = '\0';
		}
	}
	kapi_spin_unlock_irqrestore(&g_session_lock, flags);
	return rc;
}

static void start_session(const struct ktrace_config_req *cfg) {
	int deferred = (cfg->cfg_flags & KTRACE_CFG_DEFERRED_MMAP) != 0;

	engine_reset();
	memcpy(&g_run_cfg, cfg, sizeof(g_run_cfg));
	g_target.base = 0;
	g_target.range_count = deferred ? 0 : g_run_cfg.range_count;
	g_target.entry_pc = deferred ? 0 : g_run_cfg.entry_pc;
	memcpy(g_target.ranges, g_run_cfg.ranges, g_target.range_count * sizeof(g_target.ranges[0]));
	__atomic_store_n(&g_target.pid, deferred ? 0 : g_run_cfg.target_pid, __ATOMIC_RELEASE);
	__atomic_store_n(&g_waiting_mmap, deferred, __ATOMIC_RELEASE);
	__atomic_store_n(&g_draining, 0u, __ATOMIC_RELEASE);
	__atomic_store_n(&g_stop_reason, KTRACE_STOP_UNKNOWN, __ATOMIC_RELAXED);
	__atomic_store_n(&g_running, 1u, __ATOMIC_RELEASE);
}

static void log_start(const struct ktrace_config_req *cfg) {
	if (cfg->cfg_flags & KTRACE_CFG_DEFERRED_MMAP) {
		logi("trace armed deferred uid=%u file=%s file_off=0x%llx seg_va=0x%llx entry_off=0x%llx\n",
			cfg->target_uid, cfg->match_name,
			(unsigned long long)cfg->match_file_off,
			(unsigned long long)cfg->match_seg_vaddr,
			(unsigned long long)cfg->deferred_entry_off);
	} else {
		logi("trace started pid=%d ranges=%u entry=0x%llx\n",
			cfg->target_pid, cfg->range_count, (unsigned long long)cfg->entry_pc);
	}
}

int tracer_start(void) {
	struct ktrace_config_req cfg;
	unsigned long flags = kapi_spin_lock_irqsave(&g_session_lock);
	int rc;

	if (session_running() || g_start_state != KT_START_IDLE || g_stops_in_progress) {
		kapi_spin_unlock_irqrestore(&g_session_lock, flags);
		return -EBUSY;
	}
	memcpy(&cfg, &g_saved_cfg, sizeof(cfg));
	rc = validate_config(&cfg);
	if (rc) {
		kapi_spin_unlock_irqrestore(&g_session_lock, flags);
		return rc;
	}
	g_start_state = KT_START_RESETTING;
	while (!hooks_try_pause()) {
		kapi_spin_unlock_irqrestore(&g_session_lock, flags);
		kapi_sync_rcu();
		flags = kapi_spin_lock_irqsave(&g_session_lock);
		if (g_start_state == KT_START_CANCELLED) {
			rc = -ECANCELED;
			goto done;
		}
	}

	rc = ring_reset();
	if (!rc)
		start_session(&cfg);
	hooks_resume();
done:
	g_start_state = KT_START_IDLE;
	kapi_spin_unlock_irqrestore(&g_session_lock, flags);
	if (!rc)
		log_start(&cfg);
	return rc;
}

int tracer_stop(void) {
	unsigned long flags = kapi_spin_lock_irqsave(&g_session_lock);
	int was_running;

	g_stops_in_progress++;
	if (g_start_state == KT_START_RESETTING)
		g_start_state = KT_START_CANCELLED;
	__atomic_store_n(&g_waiting_mmap, 0u, __ATOMIC_RELEASE);
	__atomic_store_n(&g_draining, 0u, __ATOMIC_RELEASE);
	was_running = __atomic_exchange_n(&g_running, 0u, __ATOMIC_ACQ_REL);
	if (was_running)
		set_stop_reason(KTRACE_STOP_REQUEST);
	kapi_spin_unlock_irqrestore(&g_session_lock, flags);

	if (was_running)
		logi("trace stopped total_steps=%llu dropped=%llu\n",
			(unsigned long long)engine_total_steps(),
			(unsigned long long)ring_dropped_total());
	hwbp_clear_all_cpus();
	engine_wait_bp_idle(500u);

	flags = kapi_spin_lock_irqsave(&g_session_lock);
	g_stops_in_progress--;
	kapi_spin_unlock_irqrestore(&g_session_lock, flags);
	return 0;
}

int tracer_drain_stop(void) {
	unsigned long flags = kapi_spin_lock_irqsave(&g_session_lock);
	int running = session_running();

	if (running) {
		__atomic_store_n(&g_waiting_mmap, 0u, __ATOMIC_RELEASE);
		__atomic_store_n(&g_draining, 1u, __ATOMIC_RELEASE);
	}
	kapi_spin_unlock_irqrestore(&g_session_lock, flags);

	if (!running)
		return 0;
	engine_begin_drain_stop();
	logi("trace drain-stop active_threads=%u running=%u\n",
		engine_active_threads(), session_running());
	return 0;
}

void tracer_prepare_unload(void) {
	tracer_stop();
	engine_wait_bp_idle(5000u);
}

void tracer_get_status(struct ktrace_status_rsp *out) {
	const struct kt_kapi_ctx *kapi = kapi_get();
	unsigned long flags;

	if (!out)
		return;
	flags = kapi_spin_lock_irqsave(&g_session_lock);
	out->running = session_running();
	out->resolved_pid = __atomic_load_n(&g_target.pid, __ATOMIC_ACQUIRE);
	out->waiting_mmap = session_waiting_mmap();
	out->resolved_base = g_target.base;
	out->resolved_entry_pc = g_target.entry_pc;
	engine_get_status(out);
	out->stop_reason = __atomic_load_n(&g_stop_reason, __ATOMIC_ACQUIRE);
	ring_get_status(out);
	kapi_spin_unlock_irqrestore(&g_session_lock, flags);
	out->kernel_version = kapi ? kapi->kernel_version : 0;
	out->btf_ready = (kapi && kapi->btf.ready) ? 1u : 0u;
}

#include "tracer.h"

#include <asm/current.h>
#include <asm/ptrace.h>
#include <hook.h>
#include <kputils.h>
#include <linux/errno.h>
#include <linux/string.h>
#include <log.h>
#include <syscall.h>

#include "kapi/kapi.h"
#include "hwbp.h"
#include "ring.h"

static struct ktrace_config_req g_saved_cfg;
static struct ktrace_config_req g_cfg;
static struct kt_thread_slot g_threads[KTRACE_MAX_THREADS];
static int32_t g_target_pid;
static uint32_t g_running;
static uint32_t g_waiting_mmap;
static uint64_t g_resolved_base;
static uint64_t g_resolved_entry_pc;
static uint64_t g_total_steps;
static uint64_t g_atomic_skips;
static uint64_t g_ext_skips;

#ifdef KTRACE_BENCH_INSNCACHE_AB
#include "bench_insncache.h"
#endif

static uint64_t g_hook_active;
static uint32_t g_hook_accepting;
static uint32_t g_hooks_installed;
static int g_mmap_hooked;
static int g_mmap_is_fp;

#if defined(KTRACE_BENCH_STEPCOUNT_AB) || defined(KTRACE_BENCH_HOOKCOUNT_AB)
struct kt_counter_shard {
	uint64_t value;
	uint8_t padding[56];
};
_Static_assert(sizeof(struct kt_counter_shard) == 64, "counter spacing");
#endif

#ifdef KTRACE_BENCH_STEPCOUNT_AB
/* Keep adjacent globals outside the cache lines containing live counters. */
static struct kt_counter_shard g_step_shards[KT_MAX_CPU_MAP + 2u];
static uint64_t g_shard_baseline;
static uint32_t g_step_session;

static uint64_t *global_step_counter(void) {
	return &g_total_steps;
}

static uint64_t *cpu_step_counter(void) {
	return &g_step_shards[1u + kapi_cpu_id()].value;
}

static __typeof__(&global_step_counter) g_step_counter = global_step_counter;

static uint64_t sum_step_shards(void) {
	uint64_t sum = 0;
	for (unsigned int cpu = 0; cpu < KT_MAX_CPU_MAP; cpu++)
		sum += __atomic_load_n(&g_step_shards[1u + cpu].value, __ATOMIC_RELAXED);
	return sum;
}

static uint64_t session_shard_steps(void) {
	uint64_t baseline = __atomic_load_n(&g_shard_baseline, __ATOMIC_ACQUIRE);
	return sum_step_shards() - baseline;
}

static void select_step_counter(int32_t pid, uint64_t max_steps) {
	static const char order[] = "ABBABAAB";
	uint32_t index = __atomic_fetch_add(&g_step_session, 1u, __ATOMIC_RELAXED);
	char mode = order[index % (sizeof(order) - 1u)];
	/* A capped session needs the global increment result for every decision. */
	__atomic_store_n(&g_shard_baseline, sum_step_shards(), __ATOMIC_RELEASE);
	__atomic_store_n(&g_step_counter, mode == 'B' && !max_steps ? cpu_step_counter : global_step_counter,
		__ATOMIC_RELEASE);
	logi("stepcount-ab session=%u pid=%d mode=%c\n", index + 1u, pid, mode);
}
#endif

static inline uint64_t current_step_total(void) {
#ifdef KTRACE_BENCH_STEPCOUNT_AB
	if (__atomic_load_n(&g_step_counter, __ATOMIC_ACQUIRE) == cpu_step_counter)
		return session_shard_steps();
#endif
	return __atomic_load_n(&g_total_steps, __ATOMIC_RELAXED);
}

#ifdef KTRACE_BENCH_HOOKCOUNT_AB
static struct kt_counter_shard g_hook_shards[KT_MAX_CPU_MAP + 2u];
static uint32_t g_hook_session;
static char g_entry_counter;
static char g_terminal_counter;

static uint64_t *global_hook_counter(void) {
	return &g_hook_active;
}

static uint64_t *cpu_hook_counter(void) {
	return &g_hook_shards[1u + kapi_cpu_id()].value;
}

static __typeof__(&global_hook_counter) g_hook_counter = global_hook_counter;

static char hook_counter_mode(const uint64_t *counter) {
	return counter == &g_hook_active ? 'A' : 'B';
}

static void select_hook_counter(int32_t pid) {
	static const char order[] = "ABBABAAB";
	uint32_t index = __atomic_fetch_add(&g_hook_session, 1u, __ATOMIC_RELAXED);
	char mode = order[index % (sizeof(order) - 1u)];
	__atomic_store_n(&g_entry_counter, '-', __ATOMIC_RELAXED);
	__atomic_store_n(&g_terminal_counter, '-', __ATOMIC_RELAXED);
	__atomic_store_n(&g_hook_counter, mode == 'A' ? global_hook_counter : cpu_hook_counter,
		__ATOMIC_RELEASE);
	logi("hookcount-ab session=%u pid=%d mode=%c\n", index + 1u, pid, mode);
}
#endif

static inline uint64_t *hook_counter_for_call(void) {
#ifdef KTRACE_BENCH_HOOKCOUNT_AB
	return __atomic_load_n(&g_hook_counter, __ATOMIC_ACQUIRE)();
#else
	return &g_hook_active;
#endif
}

static int hook_gate_enter(uint64_t *counter) {
	__atomic_add_fetch(counter, 1, __ATOMIC_ACQ_REL);
	return __atomic_load_n(&g_hook_accepting, __ATOMIC_ACQUIRE) != 0;
}

static void hook_gate_leave(uint64_t *counter) {
	__atomic_sub_fetch(counter, 1, __ATOMIC_RELEASE);
}

static inline int hooks_active(void) {
#ifdef KTRACE_BENCH_HOOKCOUNT_AB
	for (unsigned int cpu = 0; cpu < KT_MAX_CPU_MAP; cpu++) {
		if (__atomic_load_n(&g_hook_shards[1u + cpu].value, __ATOMIC_ACQUIRE))
			return 1;
	}
#endif
	return __atomic_load_n(&g_hook_active, __ATOMIC_ACQUIRE) != 0;
}

static inline int is_load_exclusive(uint32_t insn) {
	return (insn & 0x3FC00000u) == 0x08400000u;
}

static inline int is_store_exclusive(uint32_t insn) {
	return (insn & 0x3FC00000u) == 0x08000000u;
}

static inline int is_svc_insn(uint32_t insn) {
	return (insn & 0xFFE0001Fu) == 0xD4000001u;
}

static int64_t sign_extend(uint64_t val, uint32_t bits) {
	uint64_t shift = 64u - bits;
	return (int64_t)(val << shift) >> shift;
}

static int decode_branch_target(uint64_t pc, uint32_t insn, uint64_t *target) {
	int64_t offset;

	if ((insn & 0xFF000010u) == 0x54000000u) {
		offset = sign_extend((insn >> 5) & 0x7ffffu, 19u) << 2;
		*target = (uint64_t)((int64_t)pc + offset);
		return 1;
	}
	if ((insn & 0x7E000000u) == 0x34000000u) {
		offset = sign_extend((insn >> 5) & 0x7ffffu, 19u) << 2;
		*target = (uint64_t)((int64_t)pc + offset);
		return 1;
	}
	if ((insn & 0x7E000000u) == 0x36000000u) {
		offset = sign_extend((insn >> 5) & 0x3fffu, 14u) << 2;
		*target = (uint64_t)((int64_t)pc + offset);
		return 1;
	}
	if ((insn & 0xFC000000u) == 0x14000000u) {
		offset = sign_extend(insn & 0x3ffffffu, 26u) << 2;
		*target = (uint64_t)((int64_t)pc + offset);
		return 1;
	}
	return 0;
}

static int scan_atomic_exits(uint64_t ldxr_pc, uint64_t *exit_a, uint64_t *exit_b) {
	uint32_t insns[KT_ATOMIC_SCAN_MAX];
	uint32_t stxr_idx = 0;
	uint32_t i;

	*exit_a = 0;
	*exit_b = 0;

	for (i = 1; i < KT_ATOMIC_SCAN_MAX; i++) {
		uint32_t val = 0;
		if (kapi_read_user_u32_nofault(ldxr_pc + (uint64_t)i * 4u, &val) != 0)
			return -EFAULT;
		insns[i] = val;
		if (is_store_exclusive(val)) {
			stxr_idx = i;
			break;
		}
	}
	if (!stxr_idx)
		return -ENOENT;

	*exit_a = ldxr_pc + (uint64_t)(stxr_idx + 1u) * 4u;

	for (i = 1; i < stxr_idx; i++) {
		uint64_t target = 0;
		if (decode_branch_target(ldxr_pc + (uint64_t)i * 4u, insns[i], &target)) {
			if (target < ldxr_pc || target > ldxr_pc + (uint64_t)stxr_idx * 4u) {
				if (target != *exit_a) {
					*exit_b = target;
					break;
				}
			}
		}
	}
	return 0;
}

static int in_trace_ranges(uint64_t pc) {
	uint32_t i;

	if (!g_cfg.range_count)
		return 1;
	for (i = 0; i < g_cfg.range_count && i < KTRACE_MAX_RANGES; i++) {
		if (pc >= g_cfg.ranges[i].start && pc < g_cfg.ranges[i].end)
			return 1;
	}
	return 0;
}

static inline int thread_key_matches(const struct kt_thread_key *key, int32_t tid) {
	if (__atomic_load_n(&key->state, __ATOMIC_ACQUIRE) < KT_THR_STEPPING)
		return 0;
#if defined(KTRACE_BENCH_SLOTCACHE_AB) || defined(KTRACE_BENCH_SLOTMETA_AB)
	return __atomic_load_n(&key->tid, __ATOMIC_RELAXED) == tid;
#else
	return key->tid == tid;
#endif
}

static inline void set_slot_tid(struct kt_thread_slot *slot, int32_t tid) {
#if defined(KTRACE_BENCH_SLOTCACHE_AB) || defined(KTRACE_BENCH_SLOTMETA_AB)
	__atomic_store_n(&slot->key.tid, tid, __ATOMIC_RELAXED);
#else
	slot->key.tid = tid;
#endif
}

static struct kt_thread_slot *find_thread_slot(int32_t tid) {
	uint32_t i;

	for (i = 0; i < KTRACE_MAX_THREADS; i++) {
		if (thread_key_matches(&g_threads[i].key, tid))
			return &g_threads[i];
	}
	return 0;
}

#if defined(KTRACE_BENCH_SLOTCACHE_AB) || defined(KTRACE_BENCH_SLOTMETA_AB)
static uint32_t g_slot_session;
static uint32_t g_first_slot;
static uint32_t g_terminal_slot;
#endif

#ifdef KTRACE_BENCH_SLOTCACHE_AB
/* A hint points into the fixed slot array. The live state and TID remain authoritative. */
static struct kt_thread_slot *g_last_step_slot[KT_MAX_CPU_MAP];
static uint32_t g_slot_misses;

static struct kt_thread_slot *cached_step_slot(int32_t tid) {
	uint16_t cpu = kapi_cpu_id();
	struct kt_thread_slot *slot = __atomic_load_n(&g_last_step_slot[cpu], __ATOMIC_RELAXED);
	if (slot && thread_key_matches(&slot->key, tid))
		return slot;

	__atomic_fetch_add(&g_slot_misses, 1u, __ATOMIC_RELAXED);
	slot = find_thread_slot(tid);
	__atomic_store_n(&g_last_step_slot[cpu], slot, __ATOMIC_RELAXED);
	return slot;
}

static __typeof__(&find_thread_slot) g_step_slot_lookup = find_thread_slot;

#elif defined(KTRACE_BENCH_SLOTMETA_AB)
struct kt_key_layout {
	const uint8_t *base;
	uint32_t stride;
};

static struct kt_thread_key g_compact_keys[KTRACE_MAX_THREADS];
_Static_assert(__builtin_offsetof(struct kt_thread_slot, key) == 0, "embedded key offset");
_Static_assert(sizeof(struct kt_thread_key) == 8, "compact key stride");
_Static_assert(sizeof(struct kt_thread_slot) == 320, "embedded key stride");
static const struct kt_key_layout g_embedded_layout = {
	(const uint8_t *)&g_threads, sizeof(g_threads[0])
};
static const struct kt_key_layout g_compact_layout = {
	(const uint8_t *)&g_compact_keys, sizeof(g_compact_keys[0])
};
static const struct kt_key_layout *g_key_layout = &g_embedded_layout;
static uint32_t g_meta_fallbacks;

static struct kt_thread_slot *scan_step_metadata(int32_t tid) {
	const struct kt_key_layout *layout = __atomic_load_n(&g_key_layout, __ATOMIC_ACQUIRE);
	const uint8_t *cursor = layout->base;
	uint32_t stride = layout->stride;
	for (uint32_t i = 0; i < KTRACE_MAX_THREADS; i++, cursor += stride) {
		const struct kt_thread_key *key = (const struct kt_thread_key *)cursor;
		if (thread_key_matches(key, tid) && thread_key_matches(&g_threads[i].key, tid))
			return &g_threads[i];
	}
	__atomic_fetch_add(&g_meta_fallbacks, 1u, __ATOMIC_RELAXED);
	return find_thread_slot(tid);
}
#endif

#if defined(KTRACE_BENCH_SLOTCACHE_AB) || defined(KTRACE_BENCH_SLOTMETA_AB)
static void select_step_slot_lookup(int32_t pid) {
	static const char order[] = "ABBABAAB";
	uint32_t index = __atomic_fetch_add(&g_slot_session, 1u, __ATOMIC_RELAXED);
	char mode = order[index % (sizeof(order) - 1u)];
	/* After the natural-position block, place the first real thread in slot 31. */
	__atomic_store_n(&g_first_slot, index < 88u ? 0u : 31u, __ATOMIC_RELAXED);
	__atomic_store_n(&g_terminal_slot, KTRACE_MAX_THREADS, __ATOMIC_RELAXED);
#ifdef KTRACE_BENCH_SLOTCACHE_AB
	__atomic_store_n(&g_slot_misses, 0u, __ATOMIC_RELAXED);
	for (unsigned int cpu = 0; cpu < KT_MAX_CPU_MAP; cpu++)
		__atomic_store_n(&g_last_step_slot[cpu], 0, __ATOMIC_RELAXED);
	__atomic_store_n(&g_step_slot_lookup, mode == 'A' ? find_thread_slot : cached_step_slot,
		__ATOMIC_RELEASE);
	logi("slotcache-ab session=%u pid=%d mode=%c\n", index + 1u, pid, mode);
#else
	for (uint32_t i = 0; i < KTRACE_MAX_THREADS; i++)
		__atomic_store_n(&g_compact_keys[i].state, KT_THR_FREE, __ATOMIC_RELEASE);
	__atomic_store_n(&g_meta_fallbacks, 0u, __ATOMIC_RELAXED);
	__atomic_store_n(&g_key_layout, mode == 'A' ? &g_embedded_layout : &g_compact_layout,
		__ATOMIC_RELEASE);
	logi("slotmeta-ab session=%u pid=%d mode=%c\n", index + 1u, pid, mode);
#endif
}
#endif

static struct kt_thread_slot *acquire_thread_slot(int32_t tid) {
	struct kt_thread_slot *slot = find_thread_slot(tid);

	if (slot)
		return slot;

#if defined(KTRACE_BENCH_SLOTCACHE_AB) || defined(KTRACE_BENCH_SLOTMETA_AB)
	uint32_t first_slot = __atomic_load_n(&g_first_slot, __ATOMIC_RELAXED);
#else
	const uint32_t first_slot = 0;
#endif
	for (uint32_t offset = 0; offset < KTRACE_MAX_THREADS; offset++) {
		uint32_t i = (first_slot + offset) % KTRACE_MAX_THREADS;
		uint32_t expected = KT_THR_FREE;
		if (__atomic_compare_exchange_n(&g_threads[i].key.state, &expected,
			KT_THR_INITING, 0, __ATOMIC_ACQ_REL, __ATOMIC_RELAXED)) {
#if defined(KTRACE_BENCH_SLOTCACHE_AB) || defined(KTRACE_BENCH_SLOTMETA_AB)
			/* Keep the reservation visible until the new slot owner is published. */
			memset(&g_threads[i].return_va, 0,
				sizeof(g_threads[i]) - __builtin_offsetof(struct kt_thread_slot, return_va));
#else
			memset(&g_threads[i], 0, sizeof(g_threads[i]));
#endif
			set_slot_tid(&g_threads[i], tid);
#ifdef KTRACE_BENCH_SLOTMETA_AB
			/* Publish searchable ownership before the slot becomes active. */
			__atomic_store_n(&g_compact_keys[i].tid, tid, __ATOMIC_RELAXED);
			__atomic_store_n(&g_compact_keys[i].state, KT_THR_STEPPING, __ATOMIC_RELEASE);
#endif
			__atomic_store_n(&g_threads[i].key.state, KT_THR_STEPPING, __ATOMIC_RELEASE);
			return &g_threads[i];
		}
	}
	return 0;
}

static void release_thread_slot(struct kt_thread_slot *slot) {
	if (!slot)
		return;
	set_slot_tid(slot, 0);
	slot->return_va = 0;
	slot->atomic_exit_a = 0;
	slot->atomic_exit_b = 0;
	slot->has_prev_regs = 0;
#ifdef KTRACE_BENCH_SLOTMETA_AB
	__atomic_store_n(&g_compact_keys[slot - g_threads].state, KT_THR_FREE, __ATOMIC_RELEASE);
#endif
	__atomic_store_n(&slot->key.state, KT_THR_FREE, __ATOMIC_RELEASE);
}

#ifdef KTRACE_BENCH_REGS_AB
static void writeback_all(uint64_t *prev, const uint64_t *cur, uint64_t mask) {
	(void)mask;
	memcpy(prev, cur, KTRACE_REG_COUNT * sizeof(*cur));
}

static void writeback_changed(uint64_t *prev, const uint64_t *cur, uint64_t mask) {
	while (mask) {
		unsigned int index = (unsigned int)__builtin_ctzll(mask);
		prev[index] = cur[index];
		mask &= mask - 1;
	}
}

static __typeof__(&writeback_all) g_delta_writeback = writeback_all;
static uint32_t g_regs_bench_session;

static void select_reg_writeback(int32_t target_pid) {
	static const char order[] = "ABBABAAB";
	uint32_t index = __atomic_fetch_add(&g_regs_bench_session, 1u, __ATOMIC_RELAXED);
	char mode = order[index % (sizeof(order) - 1u)];
	__atomic_store_n(&g_delta_writeback, mode == 'A' ? writeback_all : writeback_changed,
		__ATOMIC_RELEASE);
	logi("regs-ab session=%u pid=%d mode=%c\n", index + 1u, target_pid, mode);
}
#endif

#ifdef KTRACE_BENCH_REGINPUT_AB
static const struct user_pt_regs *staged_input(const struct user_pt_regs *frame,
	struct user_pt_regs *scratch) {
	for (uint32_t i = 0; i < 31u; i++)
		scratch->regs[i] = frame->regs[i];
	scratch->sp = frame->sp;
	scratch->pstate = frame->pstate;
	return scratch;
}

static const struct user_pt_regs *direct_input(const struct user_pt_regs *frame,
	struct user_pt_regs *scratch) {
	(void)scratch;
	return frame;
}

static __typeof__(&staged_input) g_reg_input = staged_input;

static void select_reg_input(int32_t target_pid) {
	static const char order[] = "ABBABAAB";
	static uint32_t session;
	uint32_t index = __atomic_fetch_add(&session, 1u, __ATOMIC_RELAXED);
	char mode = order[index % (sizeof(order) - 1u)];
	__atomic_store_n(&g_reg_input, mode == 'A' ? staged_input : direct_input, __ATOMIC_RELEASE);
	logi("reginput-ab session=%u pid=%d mode=%c\n", index + 1u, target_pid, mode);
}

#endif

#if defined(KTRACE_BENCH_REGINPUT_AB) || defined(KTRACE_RELEASE_CANDIDATE)
static inline uint64_t input_word(const struct user_pt_regs *frame, uint32_t i) {
	if (i < 31u)
		return frame->regs[i];
	return i == 31u ? frame->sp : frame->pstate;
}
#else
static inline uint64_t input_word(const uint64_t *snapshot, uint32_t i) {
	return snapshot[i];
}
#endif

#ifdef KTRACE_BENCH_OUTERIRQ_AB
static uint32_t g_outer_session;
static uint32_t g_wide_irq;
/* Count full frames only. Indices are the policy and incoming DAIF.I at publication. */
static uint32_t g_irq_samples[2][2];

static void select_outer_irq(int32_t pid) {
	static const char order[] = "ABBABAAB";
	uint32_t index = __atomic_fetch_add(&g_outer_session, 1u, __ATOMIC_RELAXED);
	char mode = order[index % (sizeof(order) - 1u)];
	for (unsigned int wide = 0; wide < 2; wide++)
		for (unsigned int masked = 0; masked < 2; masked++)
			__atomic_store_n(&g_irq_samples[wide][masked], 0u, __ATOMIC_RELAXED);
	__atomic_store_n(&g_wide_irq, mode == 'A', __ATOMIC_RELEASE);
	logi("outerirq-ab session=%u pid=%d mode=%c\n", index + 1u, pid, mode);
}

static void report_outer_irq(int32_t pid) {
	logi("outerirq-check session=%u pid=%d wide_clear=%u wide_masked=%u narrow_clear=%u narrow_masked=%u\n",
		__atomic_load_n(&g_outer_session, __ATOMIC_RELAXED), pid,
		__atomic_load_n(&g_irq_samples[1][0], __ATOMIC_RELAXED),
		__atomic_load_n(&g_irq_samples[1][1], __ATOMIC_RELAXED),
		__atomic_load_n(&g_irq_samples[0][0], __ATOMIC_RELAXED),
		__atomic_load_n(&g_irq_samples[0][1], __ATOMIC_RELAXED));
}
#endif

static void emit_record(struct kt_thread_slot *slot, const struct pt_regs *regs,
	uint32_t insn, uint16_t flags, int force_full) {
#ifdef KTRACE_BENCH_REGINPUT_AB
	struct user_pt_regs scratch;
	const struct user_pt_regs *cur;
#elif defined(KTRACE_RELEASE_CANDIDATE)
	const struct user_pt_regs *cur = &regs->user_regs;
#else
	uint64_t cur[KTRACE_REG_COUNT];
#endif
	uint64_t vals[KTRACE_REG_COUNT];
	uint64_t mask = 0;
	uint32_t count = 0;
	uint32_t i;
	uint64_t irq_flags;
	uint16_t cpu;
	struct ktrace_record_hdr hdr;
	int full;
	int push_rc;

#ifdef KTRACE_BENCH_REGINPUT_AB
	cur = __atomic_load_n(&g_reg_input, __ATOMIC_RELAXED)(&regs->user_regs, &scratch);
#elif !defined(KTRACE_RELEASE_CANDIDATE)
	for (i = 0; i < 31u; i++)
		cur[i] = regs->regs[i];
	cur[31] = regs->sp;
	cur[32] = regs->pstate;
#endif

#ifdef KTRACE_BENCH_OUTERIRQ_AB
	uint32_t wide = __atomic_load_n(&g_wide_irq, __ATOMIC_ACQUIRE);
	uint64_t outer_flags = 0;
	if (wide)
		outer_flags = kapi_irq_save();
	/* Pack thread-local data first. The protected CPU lookup below also handles migration. */
	full = force_full || !slot->has_prev_regs ||
		((slot->step_count & (KT_FULL_FRAME_INTERVAL - 1u)) == 0);
#else
	irq_flags = kapi_irq_save();
#ifdef KTRACE_BENCH_CPUID_AB
	cpu = kapi_bench_record_cpu();
#else
	cpu = kapi_cpu_id();
#endif

	full = force_full || !slot->has_prev_regs ||
		(slot->last_cpu != cpu) ||
		((slot->step_count & (KT_FULL_FRAME_INTERVAL - 1u)) == 0);
#endif

	if (full) {
		for (i = 0; i < KTRACE_REG_COUNT; i++) {
			mask |= (1ULL << i);
			vals[count++] = input_word(cur, i);
		}
		flags |= KTRACE_REC_FULL_REGS;
	} else {
		for (i = 0; i < KTRACE_REG_COUNT; i++) {
			uint64_t value = input_word(cur, i);
			if (value != slot->prev_regs[i]) {
				mask |= (1ULL << i);
				vals[count++] = value;
			}
		}
	}

#ifdef KTRACE_BENCH_OUTERIRQ_AB
	/* Every writer selects its ring, timestamps and publishes under the same guard. */
	irq_flags = kapi_irq_save();
	cpu = kapi_cpu_id();
	if (!full && slot->last_cpu != cpu) {
		full = 1;
		count = KTRACE_REG_COUNT;
		mask = (1ULL << KTRACE_REG_COUNT) - 1u;
		flags |= KTRACE_REC_FULL_REGS;
		memcpy(vals, cur, sizeof(vals));
	}
#endif
	hdr.timestamp = kapi_timestamp();
	hdr.pc = regs->pc;
	hdr.reg_mask = mask;
	hdr.tid = (uint32_t)slot->key.tid;
	hdr.insn = insn;
	hdr.cpu = cpu;
	hdr.flags = flags;
	hdr.reserved = 0;

	push_rc = ring_push_record_irqoff(cpu, &hdr, vals, count);
	kapi_irq_restore(irq_flags);
#ifdef KTRACE_BENCH_OUTERIRQ_AB
	if (wide)
		kapi_irq_restore(outer_flags);
	if (full && push_rc == 0) {
		unsigned int masked = (irq_flags & PSR_I_BIT) != 0;
		__atomic_fetch_add(&g_irq_samples[wide][masked], 1u, __ATOMIC_RELAXED);
	}
#endif

	if (push_rc == 0) {
#if defined(KTRACE_BENCH_REGINPUT_AB) || defined(KTRACE_RELEASE_CANDIDATE)
		memcpy(slot->prev_regs, cur->regs, sizeof(cur->regs));
		slot->prev_regs[31] = cur->sp;
		slot->prev_regs[32] = cur->pstate;
#elif defined(KTRACE_BENCH_REGS_AB)
		if (full)
			memcpy(slot->prev_regs, cur, sizeof(cur));
		else
			__atomic_load_n(&g_delta_writeback, __ATOMIC_RELAXED)(slot->prev_regs, cur, mask);
#else
		memcpy(slot->prev_regs, cur, sizeof(cur));
#endif
		slot->last_cpu = cpu;
		slot->has_prev_regs = 1;
	} else {
		slot->has_prev_regs = 0;
	}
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
		if (__atomic_load_n(&g_threads[i].key.state, __ATOMIC_ACQUIRE) != KT_THR_FREE)
			active++;
	}
	return active;
}

static void finish_or_rearm_thread(struct task_struct *task, struct pt_regs *regs,
	struct kt_thread_slot *slot) {
	disarm_current_thread(task, regs, slot);
	if (g_cfg.cfg_flags & KTRACE_CFG_ONCE) {
		if (count_active_threads() == 0)
			__atomic_store_n(&g_running, 0u, __ATOMIC_RELEASE);
	} else if (g_cfg.entry_pc) {
		hwbp_set_current(KT_HWBP_SLOT_MAIN, g_cfg.entry_pc);
	}
}

static void single_step_before(hook_fargs3_t *args, void *udata) {
	struct pt_regs *regs;
	struct task_struct *task;
	struct kt_thread_slot *slot;
	int32_t tgid;
	int32_t tid;
	uint32_t insn = 0;
	uint64_t steps;
	uint64_t diff;

	(void)udata;
	uint64_t *counter_ref = hook_counter_for_call();
	if (!hook_gate_enter(counter_ref))
		goto out;

	regs = (struct pt_regs *)args->arg2;
	if (!regs || !user_mode(regs))
		goto out;

	task = current;
	tgid = kapi_task_tgid(task);
	if (tgid <= 0 || tgid != __atomic_load_n(&g_target_pid, __ATOMIC_ACQUIRE))
		goto out;

	tid = kapi_task_pid(task);
#ifdef KTRACE_BENCH_SLOTCACHE_AB
	slot = __atomic_load_n(&g_step_slot_lookup, __ATOMIC_ACQUIRE)(tid);
#elif defined(KTRACE_BENCH_SLOTMETA_AB)
	slot = scan_step_metadata(tid);
#else
	slot = find_thread_slot(tid);
#endif

	if (!__atomic_load_n(&g_running, __ATOMIC_ACQUIRE)) {
		if (slot) {
			disarm_current_thread(task, regs, slot);
			args->skip_origin = 1;
			args->ret = 0;
		}
		goto out;
	}

	if (!slot) {
		slot = acquire_thread_slot(tid);
		if (!slot) {
			kapi_disable_single_step(task);
			regs->pstate &= ~DBG_SPSR_SS;
			args->skip_origin = 1;
			args->ret = 0;
			goto out;
		}
	}

#ifdef KTRACE_BENCH_STEPCOUNT_AB
	uint64_t *counter = __atomic_load_n(&g_step_counter, __ATOMIC_ACQUIRE)();
#else
	uint64_t *counter = &g_total_steps;
#endif
	steps = __atomic_add_fetch(counter, 1, __ATOMIC_RELAXED);
	if (g_cfg.max_steps && steps > g_cfg.max_steps) {
		__atomic_store_n(&g_running, 0u, __ATOMIC_RELEASE);
		disarm_current_thread(task, regs, slot);
		args->skip_origin = 1;
		args->ret = 0;
		goto out;
	}

#ifdef KTRACE_BENCH_INSNCACHE_AB
	read_fixture_step(regs->pc, &insn);
#else
	kapi_read_user_u32_nofault(regs->pc, &insn);
#endif

	if (g_cfg.loop_limit) {
		diff = regs->pc >= slot->last_pc ?
			regs->pc - slot->last_pc : slot->last_pc - regs->pc;
		if (diff <= 64u) {
			slot->same_window_steps++;
			if (slot->same_window_steps >= g_cfg.loop_limit) {
				emit_record(slot, regs, insn, KTRACE_REC_LOOP_BREAK, 1);
				finish_or_rearm_thread(task, regs, slot);
				args->skip_origin = 1;
				args->ret = 0;
				goto out;
			}
		} else {
			slot->same_window_steps = 0;
		}
	}

	slot->last_pc = regs->pc;
	slot->step_count++;

	if (g_cfg.range_count && !in_trace_ranges(regs->pc)) {
		uint64_t lr = regs->regs[30];
		if (in_trace_ranges(lr) && hwbp_set_current(KT_HWBP_SLOT_MAIN, lr) == 0) {
			slot->return_va = lr;
			__atomic_store_n(&slot->key.state, KT_THR_SKIP_EXT, __ATOMIC_RELEASE);
			kapi_disable_single_step(task);
			regs->pstate &= ~DBG_SPSR_SS;
			__atomic_add_fetch(&g_ext_skips, 1, __ATOMIC_RELAXED);
		} else {
#ifdef KTRACE_BENCH_HOOKCOUNT_AB
			__atomic_store_n(&g_terminal_counter, hook_counter_mode(counter_ref), __ATOMIC_RELEASE);
#elif defined(KTRACE_BENCH_SLOTCACHE_AB) || defined(KTRACE_BENCH_SLOTMETA_AB)
			__atomic_store_n(&g_terminal_slot, (uint32_t)(slot - g_threads), __ATOMIC_RELEASE);
#endif
			finish_or_rearm_thread(task, regs, slot);
		}
		args->skip_origin = 1;
		args->ret = 0;
		goto out;
	}

	emit_record(slot, regs, insn, 0, 0);

	if (is_svc_insn(insn)) {
		uint64_t next_pc = regs->pc + 4u;
		if (hwbp_set_current(KT_HWBP_SLOT_MAIN, next_pc) == 0) {
			slot->return_va = next_pc;
			__atomic_store_n(&slot->key.state, KT_THR_SKIP_SVC, __ATOMIC_RELEASE);
			kapi_disable_single_step(task);
			regs->pstate &= ~DBG_SPSR_SS;
			args->skip_origin = 1;
			args->ret = 0;
			goto out;
		}
	}

	if (is_load_exclusive(insn)) {
		uint64_t exit_a = 0;
		uint64_t exit_b = 0;
		if (scan_atomic_exits(regs->pc, &exit_a, &exit_b) == 0 &&
		    hwbp_set_current(KT_HWBP_SLOT_ATOMIC_A, exit_a) == 0) {
			slot->atomic_exit_a = exit_a;
			slot->atomic_exit_b = 0;
			if (exit_b && hwbp_set_current(KT_HWBP_SLOT_ATOMIC_B, exit_b) == 0)
				slot->atomic_exit_b = exit_b;
			__atomic_store_n(&slot->key.state, KT_THR_SKIP_ATOMIC, __ATOMIC_RELEASE);
			kapi_disable_single_step(task);
			regs->pstate &= ~DBG_SPSR_SS;
			__atomic_add_fetch(&g_atomic_skips, 1, __ATOMIC_RELAXED);
			args->skip_origin = 1;
			args->ret = 0;
			goto out;
		}
	}

	regs->pstate |= DBG_SPSR_SS;
	args->skip_origin = 1;
	args->ret = 0;

out:
	hook_gate_leave(counter_ref);
}

static void breakpoint_before(hook_fargs3_t *args, void *udata) {
	struct pt_regs *regs;
	struct task_struct *task;
	struct kt_thread_slot *slot;
	int32_t tgid;
	int32_t tid;
	uint64_t pc;
	uint32_t insn = 0;
	uint32_t st;

	(void)udata;
	uint64_t *counter_ref = hook_counter_for_call();
	if (!hook_gate_enter(counter_ref))
		goto out;

	regs = (struct pt_regs *)args->arg2;
	if (!regs || !user_mode(regs))
		goto out;

	task = current;
	tgid = kapi_task_tgid(task);
	if (tgid <= 0 || tgid != __atomic_load_n(&g_target_pid, __ATOMIC_ACQUIRE))
		goto out;

	tid = kapi_task_pid(task);
	pc = regs->pc;
	slot = find_thread_slot(tid);

	if (!__atomic_load_n(&g_running, __ATOMIC_ACQUIRE)) {
		if (slot || (g_cfg.entry_pc && pc == g_cfg.entry_pc)) {
			disarm_current_thread(task, regs, slot);
			args->skip_origin = 1;
			args->ret = 0;
		}
		goto out;
	}

	if (slot) {
		st = __atomic_load_n(&slot->key.state, __ATOMIC_ACQUIRE);
		if (st == KT_THR_SKIP_ATOMIC &&
		    (pc == slot->atomic_exit_a ||
		     (slot->atomic_exit_b && pc == slot->atomic_exit_b))) {
			hwbp_clear_current(KT_HWBP_SLOT_ATOMIC_A);
			hwbp_clear_current(KT_HWBP_SLOT_ATOMIC_B);
			slot->atomic_exit_a = 0;
			slot->atomic_exit_b = 0;
			__atomic_store_n(&slot->key.state, KT_THR_STEPPING, __ATOMIC_RELEASE);
			kapi_read_user_u32_nofault(pc, &insn);
			emit_record(slot, regs, insn, KTRACE_REC_ATOMIC_SKIP, 1);
			kapi_enable_single_step(task);
			regs->pstate |= DBG_SPSR_SS;
			args->skip_origin = 1;
			args->ret = 0;
			goto out;
		}

		if ((st == KT_THR_SKIP_EXT || st == KT_THR_SKIP_SVC) && pc == slot->return_va) {
			uint16_t rec_flags = (st == KT_THR_SKIP_EXT) ?
				KTRACE_REC_EXT_RETURN : KTRACE_REC_FULL_REGS;
			hwbp_clear_current(KT_HWBP_SLOT_MAIN);
			slot->return_va = 0;
			kapi_read_user_u32_nofault(pc, &insn);
			emit_record(slot, regs, insn, rec_flags, 1);
			if (is_svc_insn(insn) && hwbp_set_current(KT_HWBP_SLOT_MAIN, pc + 4u) == 0) {
				slot->return_va = pc + 4u;
				__atomic_store_n(&slot->key.state, KT_THR_SKIP_SVC, __ATOMIC_RELEASE);
			} else {
				__atomic_store_n(&slot->key.state, KT_THR_STEPPING, __ATOMIC_RELEASE);
				kapi_enable_single_step(task);
				regs->pstate |= DBG_SPSR_SS;
			}
			args->skip_origin = 1;
			args->ret = 0;
			goto out;
		}
	}

	if (g_cfg.entry_pc && pc == g_cfg.entry_pc) {
		hwbp_clear_current(KT_HWBP_SLOT_MAIN);
		slot = acquire_thread_slot(tid);
		if (slot) {
#ifdef KTRACE_BENCH_HOOKCOUNT_AB
			__atomic_store_n(&g_entry_counter, hook_counter_mode(counter_ref), __ATOMIC_RELEASE);
#endif
#ifdef KTRACE_BENCH_INSNCACHE_AB
			recognize_fixture(pc);
#endif
			slot->last_pc = pc;
			slot->same_window_steps = 0;
			kapi_read_user_u32_nofault(pc, &insn);
			emit_record(slot, regs, insn, KTRACE_REC_FULL_REGS, 1);
			kapi_enable_single_step(task);
			regs->pstate |= DBG_SPSR_SS;
		}
		args->skip_origin = 1;
		args->ret = 0;
	}

out:
	hook_gate_leave(counter_ref);
}

static void sync_current_task_debug(void) {
	struct task_struct *cur;
	struct kt_thread_slot *slot;
	int32_t tgid;
	int32_t tid;
	uint32_t st;

	hwbp_clear_if_armed_current();

	cur = current;
	if (!cur)
		return;

	tgid = kapi_task_tgid(cur);
	if (tgid <= 0 || tgid != __atomic_load_n(&g_target_pid, __ATOMIC_ACQUIRE))
		return;

	tid = kapi_task_pid(cur);
	slot = find_thread_slot(tid);

	if (!__atomic_load_n(&g_running, __ATOMIC_ACQUIRE)) {
		if (slot) {
			kapi_disable_single_step(cur);
			release_thread_slot(slot);
		}
		return;
	}

	if (slot) {
		st = __atomic_load_n(&slot->key.state, __ATOMIC_ACQUIRE);
		if ((st == KT_THR_SKIP_EXT || st == KT_THR_SKIP_SVC) && slot->return_va) {
			hwbp_set_current(KT_HWBP_SLOT_MAIN, slot->return_va);
		} else if (st == KT_THR_SKIP_ATOMIC && slot->atomic_exit_a) {
			hwbp_set_current(KT_HWBP_SLOT_ATOMIC_A, slot->atomic_exit_a);
			if (slot->atomic_exit_b)
				hwbp_set_current(KT_HWBP_SLOT_ATOMIC_B, slot->atomic_exit_b);
		}
		return;
	}

	if (g_cfg.entry_pc) {
		hwbp_set_current(KT_HWBP_SLOT_MAIN, g_cfg.entry_pc);
	} else {
		slot = acquire_thread_slot(tid);
		if (slot)
			kapi_enable_single_step(cur);
	}
}

static void switch_to_after(hook_fargs2_t *args, void *udata) {
	(void)args;
	(void)udata;
	uint64_t *counter_ref = hook_counter_for_call();
	if (!hook_gate_enter(counter_ref))
		goto out;
	sync_current_task_debug();
out:
	hook_gate_leave(counter_ref);
}

static void schedule_tail_after(hook_fargs1_t *args, void *udata) {
	(void)args;
	(void)udata;
	uint64_t *counter_ref = hook_counter_for_call();
	if (!hook_gate_enter(counter_ref))
		goto out;
	sync_current_task_debug();
out:
	hook_gate_leave(counter_ref);
}

static void mmap_after(hook_fargs6_t *args, void *udata) {
	uint64_t len;
	uint32_t prot;
	int32_t fd;
	uint64_t file_off;
	uint64_t ret_va;
	char name_buf[KTRACE_MAX_MATCH_NAME];
	uint32_t expected;
	int32_t tgid;
	uint64_t load_bias;
	uint64_t entry_pc;
	uint64_t irq_flags;
	uint32_t i;

	(void)udata;
	uint64_t *counter_ref = hook_counter_for_call();
	if (!hook_gate_enter(counter_ref))
		goto out;

	if (!__atomic_load_n(&g_waiting_mmap, __ATOMIC_ACQUIRE))
		goto out;
	if (!__atomic_load_n(&g_running, __ATOMIC_ACQUIRE))
		goto out;
	if ((uint32_t)current_uid() != g_cfg.target_uid)
		goto out;

	len = syscall_argn(args, 1);
	prot = (uint32_t)syscall_argn(args, 2);
	fd = (int32_t)syscall_argn(args, 4);
	file_off = syscall_argn(args, 5);
	ret_va = (uint64_t)args->ret;

	if (!(prot & KT_PROT_EXEC) || fd < 0 || !len)
		goto out;
	if (!ret_va || ret_va >= (uint64_t)-4095LL)
		goto out;
	if ((g_cfg.cfg_flags & KTRACE_CFG_MATCH_FILE_OFF) &&
	    file_off != g_cfg.match_file_off)
		goto out;
	if (kapi_fd_basename(fd, name_buf, sizeof(name_buf)) != 0)
		goto out;
	if (strcmp(name_buf, g_cfg.match_name) != 0)
		goto out;

	expected = 1u;
	if (!__atomic_compare_exchange_n(&g_waiting_mmap, &expected, 0u,
		0, __ATOMIC_ACQ_REL, __ATOMIC_RELAXED))
		goto out;

	tgid = kapi_task_tgid(current);
	if (tgid <= 0) {
		__atomic_store_n(&g_waiting_mmap, 1u, __ATOMIC_RELEASE);
		goto out;
	}

	if (g_cfg.cfg_flags & KTRACE_CFG_MATCH_FILE_OFF)
		load_bias = ret_va - g_cfg.match_seg_vaddr;
	else
		load_bias = ret_va - file_off;

	if (g_cfg.range_count > 0) {
		for (i = 0; i < g_cfg.range_count && i < KTRACE_MAX_RANGES; i++) {
			g_cfg.ranges[i].start += load_bias;
			g_cfg.ranges[i].end += load_bias;
		}
	} else {
		uint64_t aligned_len = (len + 4095ULL) & ~4095ULL;
		g_cfg.ranges[0].start = ret_va;
		g_cfg.ranges[0].end = ret_va + aligned_len;
		g_cfg.range_count = 1u;
	}

	entry_pc = g_cfg.deferred_entry_off ?
		(load_bias + g_cfg.deferred_entry_off) : 0ULL;
	g_cfg.entry_pc = entry_pc;
	g_cfg.target_pid = tgid;
	__atomic_store_n(&g_resolved_base, load_bias, __ATOMIC_RELEASE);
	__atomic_store_n(&g_resolved_entry_pc, entry_pc, __ATOMIC_RELEASE);
	__atomic_store_n(&g_target_pid, tgid, __ATOMIC_RELEASE);

	irq_flags = kapi_irq_save();
	if (__atomic_load_n(&g_running, __ATOMIC_ACQUIRE)) {
		if (entry_pc) {
			hwbp_set_current(KT_HWBP_SLOT_MAIN, entry_pc);
		} else {
			struct kt_thread_slot *slot =
				acquire_thread_slot(kapi_task_pid(current));
			if (slot)
				kapi_enable_single_step(current);
		}
	}
	kapi_irq_restore(irq_flags);

	logi("mmap auto-attach pid=%d file=%s base=0x%llx entry=0x%llx ranges=%u\n",
		tgid, name_buf,
		(unsigned long long)load_bias,
		(unsigned long long)entry_pc,
		g_cfg.range_count);

out:
	hook_gate_leave(counter_ref);
}

int tracer_init(void) {
	const struct kt_kapi_ctx *kapi = kapi_get();
	hook_err_t err;

	memset(&g_saved_cfg, 0, sizeof(g_saved_cfg));
	memset(&g_cfg, 0, sizeof(g_cfg));
	memset(g_threads, 0, sizeof(g_threads));
	g_target_pid = 0;
	g_running = 0;
	g_waiting_mmap = 0;
	g_resolved_base = 0;
	g_resolved_entry_pc = 0;
	g_total_steps = 0;
	g_atomic_skips = 0;
	g_ext_skips = 0;
	g_hooks_installed = 0;
	g_mmap_hooked = 0;
	g_mmap_is_fp = 0;
	__atomic_store_n(&g_hook_active, 0, __ATOMIC_RELAXED);
	__atomic_store_n(&g_hook_accepting, 1u, __ATOMIC_RELEASE);

	if (!kapi || !kapi->ready)
		return -EINVAL;

#ifdef KTRACE_BENCH_INSNCACHE_AB
	g_insn_cache = kapi_vzalloc(KT_MAX_CPU_MAP * sizeof(*g_insn_cache));
	if (!g_insn_cache)
		return -ENOMEM;
#endif
	err = hook_wrap(kapi->syms.single_step_handler, 3,
		single_step_before, 0, 0);
	if (err) {
#ifdef KTRACE_BENCH_INSNCACHE_AB
		kapi_vfree(g_insn_cache);
		g_insn_cache = 0;
#endif
		loge("hook single_step_handler failed: %d\n", err);
		return (int)err;
	}
	g_hooks_installed |= 1u << 0;

	err = hook_wrap(kapi->syms.breakpoint_handler, 3,
		breakpoint_before, 0, 0);
	if (err) {
		loge("hook breakpoint_handler failed: %d\n", err);
		tracer_exit();
		return (int)err;
	}
	g_hooks_installed |= 1u << 1;

	err = hook_wrap(kapi->syms.switch_to, 2,
		0, switch_to_after, 0);
	if (err) {
		loge("hook __switch_to failed: %d\n", err);
		tracer_exit();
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

void tracer_exit(void) {
	const struct kt_kapi_ctx *kapi = kapi_get();

	tracer_stop();
	__atomic_store_n(&g_hook_accepting, 0u, __ATOMIC_RELEASE);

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

	while (hooks_active())
		__atomic_signal_fence(__ATOMIC_ACQUIRE);

#ifdef KTRACE_BENCH_INSNCACHE_AB
	kapi_vfree(g_insn_cache);
	g_insn_cache = 0;
#endif
	__atomic_store_n(&g_target_pid, 0, __ATOMIC_RELEASE);
}

int tracer_configure(const struct ktrace_config_req *cfg) {
	uint32_t i;
	int deferred;

	if (!cfg || cfg->range_count > KTRACE_MAX_RANGES)
		return -EINVAL;
	if (__atomic_load_n(&g_running, __ATOMIC_ACQUIRE))
		return -EBUSY;

	deferred = (cfg->cfg_flags & KTRACE_CFG_DEFERRED_MMAP) != 0;
	if (deferred) {
		if (!g_mmap_hooked)
			return -ENOSYS;
		if (!cfg->match_name[0])
			return -EINVAL;
	} else {
		if (cfg->target_pid <= 0)
			return -EINVAL;
	}

	for (i = 0; i < cfg->range_count; i++) {
		if (cfg->ranges[i].end <= cfg->ranges[i].start)
			return -EINVAL;
	}

	memcpy(&g_saved_cfg, cfg, sizeof(g_saved_cfg));
	g_saved_cfg.match_name[KTRACE_MAX_MATCH_NAME - 1u] = '\0';
	memcpy(&g_cfg, &g_saved_cfg, sizeof(g_cfg));
	return 0;
}

#ifdef KTRACE_RELEASE_CANDIDATE
#define KT_TRACE_START_LABEL "trace ref-B01"
#else
#define KT_TRACE_START_LABEL "trace started"
#endif

int tracer_start(void) {
	int deferred;

	if (__atomic_load_n(&g_running, __ATOMIC_ACQUIRE))
		return -EBUSY;

	memcpy(&g_cfg, &g_saved_cfg, sizeof(g_cfg));
	deferred = (g_cfg.cfg_flags & KTRACE_CFG_DEFERRED_MMAP) != 0;
	if (!deferred && g_cfg.target_pid <= 0)
		return -EINVAL;
	if (deferred && (!g_mmap_hooked || !g_cfg.match_name[0]))
		return -EINVAL;

#ifdef KTRACE_BENCH_IRQ_AB
	ring_bench_select_irq_writer(g_cfg.target_pid);
#elif defined(KTRACE_BENCH_REGS_AB)
	select_reg_writeback(g_cfg.target_pid);
#elif defined(KTRACE_BENCH_REGINPUT_AB)
	select_reg_input(g_cfg.target_pid);
#elif defined(KTRACE_BENCH_CPUID_AB)
	kapi_bench_select_cpu(g_cfg.target_pid);
#elif defined(KTRACE_BENCH_HOOKCOUNT_AB)
	select_hook_counter(g_cfg.target_pid);
#elif defined(KTRACE_BENCH_SLOTCACHE_AB) || defined(KTRACE_BENCH_SLOTMETA_AB)
	select_step_slot_lookup(g_cfg.target_pid);
#elif defined(KTRACE_BENCH_OUTERIRQ_AB)
	select_outer_irq(g_cfg.target_pid);
#elif defined(KTRACE_BENCH_SCHED_AB)
	hwbp_bench_sched_start(g_cfg.target_pid);
#elif defined(KTRACE_BENCH_INSNCACHE_AB)
	int rc = select_fixture_reader(g_cfg.target_pid);
	if (rc)
		return rc;
#elif defined(KTRACE_BENCH_CODEGEN)
	static uint32_t session;
#ifdef __OPTIMIZE_SIZE__
	const char mode = 'A';
#else
	const char mode = 'B';
#endif
	logi("codegen-ab session=%u pid=%d mode=%c\n",
		__atomic_add_fetch(&session, 1u, __ATOMIC_RELAXED), g_cfg.target_pid, mode);
#endif
#if defined(KTRACE_BENCH_LAYOUT_AB) || defined(KTRACE_BENCH_READCACHE_AB)
	int rc = ring_bench_reset(g_cfg.target_pid);
	if (rc)
		return rc;
#else
	ring_reset();
#endif
	memset(g_threads, 0, sizeof(g_threads));
	__atomic_store_n(&g_total_steps, 0, __ATOMIC_RELEASE);
#ifdef KTRACE_BENCH_STEPCOUNT_AB
	select_step_counter(g_cfg.target_pid, g_cfg.max_steps);
#endif
	__atomic_store_n(&g_atomic_skips, 0, __ATOMIC_RELEASE);
	__atomic_store_n(&g_ext_skips, 0, __ATOMIC_RELEASE);
	__atomic_store_n(&g_resolved_base, 0, __ATOMIC_RELEASE);

	if (deferred) {
		__atomic_store_n(&g_resolved_entry_pc, 0, __ATOMIC_RELEASE);
		__atomic_store_n(&g_target_pid, 0, __ATOMIC_RELEASE);
		__atomic_store_n(&g_waiting_mmap, 1u, __ATOMIC_RELEASE);
		__atomic_store_n(&g_running, 1u, __ATOMIC_RELEASE);
		logi("trace armed deferred uid=%u file=%s file_off=0x%llx seg_va=0x%llx entry_off=0x%llx\n",
			g_cfg.target_uid, g_cfg.match_name,
			(unsigned long long)g_cfg.match_file_off,
			(unsigned long long)g_cfg.match_seg_vaddr,
			(unsigned long long)g_cfg.deferred_entry_off);
	} else {
		__atomic_store_n(&g_waiting_mmap, 0u, __ATOMIC_RELEASE);
		__atomic_store_n(&g_resolved_entry_pc, g_cfg.entry_pc, __ATOMIC_RELEASE);
		__atomic_store_n(&g_target_pid, g_cfg.target_pid, __ATOMIC_RELEASE);
		__atomic_store_n(&g_running, 1u, __ATOMIC_RELEASE);
		logi(KT_TRACE_START_LABEL " pid=%d ranges=%u entry=0x%llx\n",
			g_cfg.target_pid, g_cfg.range_count,
			(unsigned long long)g_cfg.entry_pc);
	}
	return 0;
}

int tracer_stop(void) {
	__atomic_store_n(&g_waiting_mmap, 0u, __ATOMIC_RELEASE);
	if (__atomic_exchange_n(&g_running, 0u, __ATOMIC_ACQ_REL))
		logi("trace stopped total_steps=%llu dropped=%llu\n",
			(unsigned long long)current_step_total(),
			(unsigned long long)ring_dropped_total());
#ifdef KTRACE_BENCH_SCHED_AB
	unsigned int sched_policy = hwbp_bench_sched_close();
#endif
	hwbp_clear_all_cpus();
#ifdef KTRACE_BENCH_SCHED_AB
	hwbp_bench_sched_report(g_cfg.target_pid, sched_policy);
#elif defined(KTRACE_BENCH_CPUID_AB)
	kapi_bench_report_cpu(g_cfg.target_pid);
#elif defined(KTRACE_BENCH_OUTERIRQ_AB)
	report_outer_irq(g_cfg.target_pid);
#elif defined(KTRACE_BENCH_INSNCACHE_AB)
	report_fixture_reads(g_cfg.target_pid);
#elif defined(KTRACE_BENCH_SLOTCACHE_AB)
	logi("slotcache-check session=%u pid=%d slot=%u misses=%u\n",
		__atomic_load_n(&g_slot_session, __ATOMIC_RELAXED), g_cfg.target_pid,
		__atomic_load_n(&g_terminal_slot, __ATOMIC_ACQUIRE),
		__atomic_load_n(&g_slot_misses, __ATOMIC_RELAXED));
#elif defined(KTRACE_BENCH_SLOTMETA_AB)
	const struct kt_key_layout *layout = __atomic_load_n(&g_key_layout, __ATOMIC_ACQUIRE);
	logi("slotmeta-check session=%u pid=%d slot=%u stride=%u fallbacks=%u\n",
		__atomic_load_n(&g_slot_session, __ATOMIC_RELAXED), g_cfg.target_pid,
		__atomic_load_n(&g_terminal_slot, __ATOMIC_ACQUIRE), layout->stride,
		__atomic_load_n(&g_meta_fallbacks, __ATOMIC_RELAXED));
#elif defined(KTRACE_BENCH_HOOKCOUNT_AB)
	/* In-flight callbacks retain the pointer acquired on entry. */
	__atomic_store_n(&g_hook_counter, global_hook_counter, __ATOMIC_RELEASE);
	logi("hookcount-check session=%u pid=%d entry=%c terminal=%c\n",
		__atomic_load_n(&g_hook_session, __ATOMIC_RELAXED), g_cfg.target_pid,
		__atomic_load_n(&g_entry_counter, __ATOMIC_ACQUIRE),
		__atomic_load_n(&g_terminal_counter, __ATOMIC_ACQUIRE));
#elif defined(KTRACE_BENCH_STEPCOUNT_AB)
	logi("stepcount-check session=%u pid=%d global=%llu sharded=%llu\n",
		__atomic_load_n(&g_step_session, __ATOMIC_RELAXED), g_cfg.target_pid,
		(unsigned long long)__atomic_load_n(&g_total_steps, __ATOMIC_RELAXED),
		(unsigned long long)session_shard_steps());
#endif
	return 0;
}

void tracer_prepare_unload(void) {
	tracer_stop();
}

void tracer_get_status(struct ktrace_status_rsp *out) {
	const struct kt_kapi_ctx *kapi = kapi_get();

	if (!out)
		return;

	out->running = __atomic_load_n(&g_running, __ATOMIC_ACQUIRE);
	out->active_threads = count_active_threads();
	out->total_steps = current_step_total();
	out->dropped_records = ring_dropped_total();
	out->atomic_skips = __atomic_load_n(&g_atomic_skips, __ATOMIC_RELAXED);
	out->ext_skips = __atomic_load_n(&g_ext_skips, __ATOMIC_RELAXED);
	out->kernel_version = kapi ? kapi->kernel_version : 0;
	out->btf_ready = (kapi && kapi->btf.ready) ? 1u : 0u;
	out->resolved_pid = __atomic_load_n(&g_target_pid, __ATOMIC_ACQUIRE);
	out->waiting_mmap = __atomic_load_n(&g_waiting_mmap, __ATOMIC_ACQUIRE);
	out->resolved_base = __atomic_load_n(&g_resolved_base, __ATOMIC_ACQUIRE);
	out->resolved_entry_pc = __atomic_load_n(&g_resolved_entry_pc, __ATOMIC_ACQUIRE);
}

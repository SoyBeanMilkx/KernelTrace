#include "hwbp.h"

#ifdef KTRACE_BENCH_SCHED_AB
#include <asm/ptrace.h>
#endif
#include <linux/errno.h>
#include <linux/string.h>
#include <log.h>

#include "kapi/kapi.h"
#include "ring.h"

static uint32_t g_brp_total;
static uint32_t g_usable_slots;
static uint32_t g_slot_reg[KT_HWBP_SLOT_MAX];
static uint32_t g_cpu_armed_mask[KTRACE_MAX_CPUS];

static void write_dbgbvr(uint32_t idx, uint64_t val) {
	switch (idx) {
	case 0:  asm volatile("msr dbgbvr0_el1, %0" :: "r"(val)); break;
	case 1:  asm volatile("msr dbgbvr1_el1, %0" :: "r"(val)); break;
	case 2:  asm volatile("msr dbgbvr2_el1, %0" :: "r"(val)); break;
	case 3:  asm volatile("msr dbgbvr3_el1, %0" :: "r"(val)); break;
	case 4:  asm volatile("msr dbgbvr4_el1, %0" :: "r"(val)); break;
	case 5:  asm volatile("msr dbgbvr5_el1, %0" :: "r"(val)); break;
	case 6:  asm volatile("msr dbgbvr6_el1, %0" :: "r"(val)); break;
	case 7:  asm volatile("msr dbgbvr7_el1, %0" :: "r"(val)); break;
	case 8:  asm volatile("msr dbgbvr8_el1, %0" :: "r"(val)); break;
	case 9:  asm volatile("msr dbgbvr9_el1, %0" :: "r"(val)); break;
	case 10: asm volatile("msr dbgbvr10_el1, %0" :: "r"(val)); break;
	case 11: asm volatile("msr dbgbvr11_el1, %0" :: "r"(val)); break;
	case 12: asm volatile("msr dbgbvr12_el1, %0" :: "r"(val)); break;
	case 13: asm volatile("msr dbgbvr13_el1, %0" :: "r"(val)); break;
	case 14: asm volatile("msr dbgbvr14_el1, %0" :: "r"(val)); break;
	case 15: asm volatile("msr dbgbvr15_el1, %0" :: "r"(val)); break;
	default: break;
	}
}

static void write_dbgbcr(uint32_t idx, uint64_t val) {
	switch (idx) {
	case 0:  asm volatile("msr dbgbcr0_el1, %0" :: "r"(val)); break;
	case 1:  asm volatile("msr dbgbcr1_el1, %0" :: "r"(val)); break;
	case 2:  asm volatile("msr dbgbcr2_el1, %0" :: "r"(val)); break;
	case 3:  asm volatile("msr dbgbcr3_el1, %0" :: "r"(val)); break;
	case 4:  asm volatile("msr dbgbcr4_el1, %0" :: "r"(val)); break;
	case 5:  asm volatile("msr dbgbcr5_el1, %0" :: "r"(val)); break;
	case 6:  asm volatile("msr dbgbcr6_el1, %0" :: "r"(val)); break;
	case 7:  asm volatile("msr dbgbcr7_el1, %0" :: "r"(val)); break;
	case 8:  asm volatile("msr dbgbcr8_el1, %0" :: "r"(val)); break;
	case 9:  asm volatile("msr dbgbcr9_el1, %0" :: "r"(val)); break;
	case 10: asm volatile("msr dbgbcr10_el1, %0" :: "r"(val)); break;
	case 11: asm volatile("msr dbgbcr11_el1, %0" :: "r"(val)); break;
	case 12: asm volatile("msr dbgbcr12_el1, %0" :: "r"(val)); break;
	case 13: asm volatile("msr dbgbcr13_el1, %0" :: "r"(val)); break;
	case 14: asm volatile("msr dbgbcr14_el1, %0" :: "r"(val)); break;
	case 15: asm volatile("msr dbgbcr15_el1, %0" :: "r"(val)); break;
	default: break;
	}
}

static void ensure_mdscr_mde(void) {
	uint64_t mdscr;

	asm volatile("mrs %0, mdscr_el1" : "=r"(mdscr));
	if (!(mdscr & KT_MDSCR_MDE)) {
		mdscr |= KT_MDSCR_MDE;
		asm volatile("msr mdscr_el1, %0" :: "r"(mdscr));
	}
}

int hwbp_init(void) {
	uint64_t dfr0;
	uint32_t i;

	memset(g_cpu_armed_mask, 0, sizeof(g_cpu_armed_mask));
	asm volatile("mrs %0, id_aa64dfr0_el1" : "=r"(dfr0));
	g_brp_total = (uint32_t)(((dfr0 >> 12) & 0xfULL) + 1ULL);
	if (g_brp_total < 2u || g_brp_total > 16u) {
		loge("unsupported hardware BRP count=%u\n", g_brp_total);
		return -ENODEV;
	}

	g_usable_slots = g_brp_total >= KT_HWBP_SLOT_MAX ? KT_HWBP_SLOT_MAX : g_brp_total;
	for (i = 0; i < g_usable_slots; i++)
		g_slot_reg[i] = g_brp_total - g_usable_slots + i;

	logi("hwbp ready total_brps=%u slots=%u base_reg=%u\n",
		g_brp_total, g_usable_slots, g_slot_reg[0]);
	return 0;
}

static void clear_all_cpu_cb(void *info) {
	(void)info;
	hwbp_clear_all_current();
}

void hwbp_exit(void) {
	hwbp_clear_all_cpus();
}

uint32_t hwbp_slot_count(void) {
	return g_usable_slots;
}

int hwbp_set_current(enum kt_hwbp_slot slot, uint64_t va) {
	uint64_t flags;
	uint16_t cpu;
	uint32_t reg_idx;

	if ((uint32_t)slot >= g_usable_slots || !va)
		return -EINVAL;

	flags = kapi_irq_save();
	cpu = kapi_cpu_id();
	reg_idx = g_slot_reg[slot];

	write_dbgbcr(reg_idx, 0ULL);
	write_dbgbvr(reg_idx, va & ~3ULL);
	write_dbgbcr(reg_idx, KT_DBGBCR_EL0_EXEC);
	ensure_mdscr_mde();
	asm volatile("isb" ::: "memory");

	if (cpu < KTRACE_MAX_CPUS)
		g_cpu_armed_mask[cpu] |= (1u << (uint32_t)slot);
	kapi_irq_restore(flags);
	return 0;
}

void hwbp_clear_current(enum kt_hwbp_slot slot) {
	uint64_t flags;
	uint16_t cpu;
	uint32_t reg_idx;

	if ((uint32_t)slot >= g_usable_slots)
		return;

	flags = kapi_irq_save();
	cpu = kapi_cpu_id();
	reg_idx = g_slot_reg[slot];

	write_dbgbcr(reg_idx, 0ULL);
	write_dbgbvr(reg_idx, 0ULL);
	asm volatile("isb" ::: "memory");

	if (cpu < KTRACE_MAX_CPUS)
		g_cpu_armed_mask[cpu] &= ~(1u << (uint32_t)slot);
	kapi_irq_restore(flags);
}

void hwbp_clear_all_current(void) {
	uint64_t flags = kapi_irq_save();
	uint16_t cpu = kapi_cpu_id();
	uint32_t i;

	for (i = 0; i < g_usable_slots; i++) {
		write_dbgbcr(g_slot_reg[i], 0ULL);
		write_dbgbvr(g_slot_reg[i], 0ULL);
	}
	asm volatile("isb" ::: "memory");
	if (cpu < KTRACE_MAX_CPUS)
		g_cpu_armed_mask[cpu] = 0u;
	kapi_irq_restore(flags);
}

void hwbp_clear_all_cpus(void) {
	kapi_on_each_cpu(clear_all_cpu_cb, 0);
}

#ifdef KTRACE_BENCH_SCHED_AB
enum sched_policy { KT_SCHED_IDLE, KT_SCHED_ALWAYS_MASK, KT_SCHED_MASK_IF_NEEDED };
struct sched_counts {
	uint64_t events[2][2]; /* incoming DAIF.I, local armed slots nonempty */
} __attribute__((aligned(64)));

static struct sched_counts g_sched_counts[KTRACE_MAX_CPUS];
static uint32_t g_sched_policy;
static uint32_t g_sched_session;

void hwbp_bench_sched_start(int32_t pid) {
	static const char order[] = "ABBABAAB";
	uint32_t index = __atomic_fetch_add(&g_sched_session, 1u, __ATOMIC_RELAXED);
	char mode = order[index % (sizeof(order) - 1u)];
	for (unsigned int cpu = 0; cpu < KTRACE_MAX_CPUS; cpu++)
		for (unsigned int masked = 0; masked < 2; masked++)
			for (unsigned int armed = 0; armed < 2; armed++)
				__atomic_store_n(&g_sched_counts[cpu].events[masked][armed], 0u, __ATOMIC_RELAXED);
	__atomic_store_n(&g_sched_policy, mode == 'A' ? KT_SCHED_ALWAYS_MASK : KT_SCHED_MASK_IF_NEEDED,
		__ATOMIC_RELEASE);
	logi("sched-ab session=%u pid=%d mode=%c\n", index + 1u, pid, mode);
}

unsigned int hwbp_bench_sched_close(void) {
	return __atomic_exchange_n(&g_sched_policy, KT_SCHED_IDLE, __ATOMIC_ACQ_REL);
}

void hwbp_bench_sched_report(int32_t pid, unsigned int policy) {
	if (policy == KT_SCHED_IDLE)
		return;
	/* stop has closed accounting and completed its synchronous all-CPU cleanup. */
	unsigned long long totals[2][2] = {{0}};
	for (unsigned int cpu = 0; cpu < KTRACE_MAX_CPUS; cpu++)
		for (unsigned int masked = 0; masked < 2; masked++)
			for (unsigned int armed = 0; armed < 2; armed++)
				totals[masked][armed] += __atomic_load_n(&g_sched_counts[cpu].events[masked][armed],
					__ATOMIC_RELAXED);
	logi("sched-check session=%u pid=%d mode=%c open_empty=%llu open_armed=%llu masked_empty=%llu masked_armed=%llu\n",
		__atomic_load_n(&g_sched_session, __ATOMIC_RELAXED), pid, policy == KT_SCHED_ALWAYS_MASK ? 'A' : 'B',
		totals[0][0], totals[0][1], totals[1][0], totals[1][1]);
}

static inline uint64_t sched_irq_flags(void) {
	uint64_t flags;
	asm volatile("mrs %0, daif" : "=r"(flags) :: "memory");
	return flags;
}

static inline void sched_mask_irq(void) {
	asm volatile("msr daifset, #2" ::: "memory");
}
#endif

void hwbp_clear_if_armed_current(void) {
#ifdef KTRACE_BENCH_SCHED_AB
	uint64_t flags = sched_irq_flags();
	unsigned int masked = (flags & PSR_I_BIT) != 0;
	if (!masked)
		sched_mask_irq();
	/* Select the policy on a stable CPU. Both arms reach the lookup with I set. */
	unsigned int policy = __atomic_load_n(&g_sched_policy, __ATOMIC_ACQUIRE);
	if (masked && policy != KT_SCHED_MASK_IF_NEEDED)
		sched_mask_irq();
#else
	uint64_t flags = kapi_irq_save();
#endif
	uint16_t cpu = kapi_cpu_id();
	uint32_t mask;
	uint32_t i;

	if (cpu >= KTRACE_MAX_CPUS)
		goto out;
	mask = g_cpu_armed_mask[cpu];
#ifdef KTRACE_BENCH_SCHED_AB
	if (policy != KT_SCHED_IDLE)
		__atomic_fetch_add(&g_sched_counts[cpu].events[masked][mask != 0], 1u, __ATOMIC_RELAXED);
#endif
	if (!mask)
		goto out;

	for (i = 0; i < g_usable_slots; i++) {
		if (mask & (1u << i)) {
			write_dbgbcr(g_slot_reg[i], 0ULL);
			write_dbgbvr(g_slot_reg[i], 0ULL);
		}
	}
	asm volatile("isb" ::: "memory");
	g_cpu_armed_mask[cpu] = 0u;
out:
#ifdef KTRACE_BENCH_SCHED_AB
	if (masked && policy == KT_SCHED_MASK_IF_NEEDED)
		return;
#endif
	kapi_irq_restore(flags);
}

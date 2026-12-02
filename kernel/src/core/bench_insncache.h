/* Included only by the single-step fixture benchmark. */
#ifndef KTRACE_BENCH_INSNCACHE_H
#define KTRACE_BENCH_INSNCACHE_H

#include "../../../bench/fixture_code.h"

#define KT_INSN_CACHE_SLOTS 1024u
struct kt_insn_entry {
	uint64_t pc;
	uint64_t session_word;
};
_Static_assert(sizeof(struct kt_insn_entry) == 16, "instruction cache slot size");

static struct kt_insn_entry (*g_insn_cache)[KT_INSN_CACHE_SLOTS];
static uint32_t g_insn_session;
static uint32_t g_fixture_words;
static uint32_t g_insn_misses;
static uint32_t g_outside_reads;

/* The runner supplies an exact extra range inside the sample's executable mapping.
 * Check all its words before allowing either timed path to use this fixture. */
static void recognize_fixture(uint64_t entry) {
	uint32_t words = 0;
	if (g_cfg.cfg_flags == KTRACE_CFG_ONCE && g_cfg.range_count == 2 &&
	    g_cfg.ranges[1].start == entry && entry >= g_cfg.ranges[0].start &&
	    g_cfg.ranges[1].end <= g_cfg.ranges[0].end) {
		uint64_t bytes = g_cfg.ranges[1].end - entry;
		const uint32_t *code = 0;
		if (bytes == sizeof(sum_code))
			code = sum_code;
		else if (bytes == sizeof(ldp_code))
			code = ldp_code;
		if (code) {
			for (; words < bytes / 4; words++) {
				uint32_t op;
				if (kapi_read_user_u32_nofault(entry + 4u * words, &op) || op != code[words]) {
					words = 0;
					break;
				}
			}
		}
	}
	__atomic_store_n(&g_fixture_words, words, __ATOMIC_RELEASE);
}

static int read_cached_fixture_word(uint64_t pc, uint32_t *out) {
	uint32_t session = __atomic_load_n(&g_insn_session, __ATOMIC_RELAXED);
	uint32_t index = (pc >> 2) & (KT_INSN_CACHE_SLOTS - 1u);
	uint64_t flags = kapi_irq_save();
	struct kt_insn_entry *entry = &g_insn_cache[kapi_cpu_id()][index];
	uint64_t saved = __atomic_load_n(&entry->session_word, __ATOMIC_ACQUIRE);
	if ((uint32_t)(saved >> 32) == session &&
	    __atomic_load_n(&entry->pc, __ATOMIC_RELAXED) == pc) {
		*out = (uint32_t)saved;
		kapi_irq_restore(flags);
		return 0;
	}
	kapi_irq_restore(flags);
	__atomic_fetch_add(&g_insn_misses, 1u, __ATOMIC_RELAXED);
	int rc = kapi_read_user_u32_nofault(pc, out);
	if (!rc) {
		/* A miss may resume on another CPU. Select the fill slot again. */
		flags = kapi_irq_save();
		entry = &g_insn_cache[kapi_cpu_id()][index];
		__atomic_store_n(&entry->pc, pc, __ATOMIC_RELAXED);
		__atomic_store_n(&entry->session_word, ((uint64_t)session << 32) | *out, __ATOMIC_RELEASE);
		kapi_irq_restore(flags);
	}
	return rc;
}

static __typeof__(&kapi_read_user_u32_nofault) g_fixture_reader = kapi_read_user_u32_nofault;

static void read_fixture_step(uint64_t pc, uint32_t *out) {
	uint32_t words = __atomic_load_n(&g_fixture_words, __ATOMIC_ACQUIRE);
	if ((pc & 3u) || pc - g_cfg.entry_pc >= words * 4u) {
		__atomic_fetch_add(&g_outside_reads, 1u, __ATOMIC_RELAXED);
		kapi_read_user_u32_nofault(pc, out);
		return;
	}
	__atomic_load_n(&g_fixture_reader, __ATOMIC_ACQUIRE)(pc, out);
}

static int select_fixture_reader(int32_t pid) {
	static const char order[] = "ABBABAAB";
	/* Never recycle a generation in this loaded module. */
	uint32_t old = __atomic_load_n(&g_insn_session, __ATOMIC_RELAXED);
	do {
		if (old == (uint32_t)-1)
			return -EOVERFLOW;
	} while (!__atomic_compare_exchange_n(&g_insn_session, &old, old + 1u, 0,
		__ATOMIC_RELAXED, __ATOMIC_RELAXED));
	char mode = order[old % (sizeof(order) - 1u)];
	__atomic_store_n(&g_fixture_words, 0u, __ATOMIC_RELAXED);
	__atomic_store_n(&g_insn_misses, 0u, __ATOMIC_RELAXED);
	__atomic_store_n(&g_outside_reads, 0u, __ATOMIC_RELAXED);
	__atomic_store_n(&g_fixture_reader, mode == 'A' ? kapi_read_user_u32_nofault : read_cached_fixture_word,
		__ATOMIC_RELEASE);
	logi("insncache-ab session=%u pid=%d mode=%c\n", old + 1u, pid, mode);
	return 0;
}

static void report_fixture_reads(int32_t pid) {
	logi("insncache-check session=%u pid=%d words=%u misses=%u outside=%u\n",
		__atomic_load_n(&g_insn_session, __ATOMIC_RELAXED), pid,
		__atomic_load_n(&g_fixture_words, __ATOMIC_ACQUIRE),
		__atomic_load_n(&g_insn_misses, __ATOMIC_RELAXED),
		__atomic_load_n(&g_outside_reads, __ATOMIC_RELAXED));
}
#endif

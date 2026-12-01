#ifndef KTRACE_CORE_HWBP_H
#define KTRACE_CORE_HWBP_H

#include <ktypes.h>

#define KT_DBGBCR_EL0_EXEC ((1ULL << 0) | (2ULL << 1) | (0xfULL << 5))
#define KT_MDSCR_MDE (1ULL << 15)

enum kt_hwbp_slot {
	KT_HWBP_SLOT_MAIN = 0,
	KT_HWBP_SLOT_ATOMIC_A = 1,
	KT_HWBP_SLOT_ATOMIC_B = 2,
	KT_HWBP_SLOT_MAX = 3,
};

int hwbp_init(void);
void hwbp_exit(void);
uint32_t hwbp_slot_count(void);

int hwbp_set_current(enum kt_hwbp_slot slot, uint64_t va);
void hwbp_clear_current(enum kt_hwbp_slot slot);
void hwbp_clear_all_current(void);
void hwbp_clear_all_cpus(void);
void hwbp_clear_if_armed_current(void);

#endif

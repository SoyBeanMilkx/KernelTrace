#ifndef KTRACE_RING_H
#define KTRACE_RING_H

#include <abi.h>
#include <ktypes.h>

#define KT_RING_CPU_BYTES_LARGE (32u * 1024u * 1024u)
#define KT_RING_CPU_BYTES_MED (16u * 1024u * 1024u)
#define KT_RING_CPU_BYTES_MIN (8u * 1024u * 1024u)
#define KT_RING_MAX_TOTAL_BYTES (256u * 1024u * 1024u)
#define KT_RING_WAIT_MAX_MS 500ULL
#define KT_RING_WAIT_IRQOFF_MS 50ULL
#define KT_RING_RETRY_LIMIT 4u
#define KT_RING_FALLBACK_CNTFRQ 20000000ULL
#define KT_RING_BP_LOW_SHIFT 2u
#define KT_RING_DRAIN_STALL_MS 15000ULL
#define KT_MAX_REC_BYTES (sizeof(struct ktrace_record_hdr) + KTRACE_REG_COUNT * sizeof(uint64_t))
#define KT_MAX_VEC_REC_BYTES (sizeof(struct ktrace_record_hdr) + KTRACE_VEC_BANK_WORDS * sizeof(uint64_t))
#define KT_MAX_STEP_BYTES (KT_MAX_REC_BYTES + 2u * KT_MAX_VEC_REC_BYTES)

typedef int (*kt_ring_keep_waiting_fn_t)(void);

struct kt_cpu_ring {
	uint8_t *data;
	uint64_t write_pos;
	uint64_t dropped;
	uint64_t dropped_snap;
	uint64_t cached_read_pos;
	uint32_t ring_bytes;
	uint32_t ring_mask;
	uint64_t read_pos __attribute__((aligned(64)));
	uint64_t drained_dropped;
};

int ring_init(void);
void ring_exit(void);
int ring_reset(void);

int ring_try_push_irqoff(uint16_t cpu, const struct ktrace_record_hdr *hdr,
	const uint64_t *reg_vals, uint32_t reg_count);
int ring_check_space_irqoff(uint16_t cpu, uint32_t need_bytes);
int ring_has_headroom_irqoff(uint16_t cpu, uint32_t need_bytes, uint32_t reserve_shift);
int ring_above_high_water_irqoff(uint16_t cpu);
int ring_above_low_water(uint16_t cpu);
int ring_drain_stalled(uint64_t max_stall_ms);
void ring_account_snap_read_error(void);
void ring_account_vec_missing(void);
void ring_account_drop_irqoff(uint16_t cpu, uint16_t flags);
int ring_wait_space(uint16_t cpu, uint32_t need_bytes, uint64_t max_wait_ms,
	kt_ring_keep_waiting_fn_t keep_waiting);
int ring_drain_to_user(void *user_buf, uint32_t user_buf_size,
	uint32_t *out_written, uint32_t *out_dropped);
uint64_t ring_dropped_total(void);
void ring_get_status(struct ktrace_status_rsp *out);

#endif

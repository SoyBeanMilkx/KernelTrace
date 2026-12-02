#ifndef KTRACE_CORE_RING_H
#define KTRACE_CORE_RING_H

#include <abi.h>
#include <ktypes.h>

#define KTRACE_MAX_CPUS 16u
#define KTRACE_RING_CPU_BYTES (8u * 1024u * 1024u)
#define KT_RING_MASK (KTRACE_RING_CPU_BYTES - 1u)
#define KT_MAX_REC_BYTES (sizeof(struct ktrace_record_hdr) + KTRACE_REG_COUNT * sizeof(uint64_t))

struct kt_cpu_ring {
	uint8_t *data;
	uint64_t write_pos;
	uint64_t dropped;
	/* The drain thread owns the cursor on this cache line. */
	uint64_t read_pos __attribute__((aligned(64)));
	uint64_t drained_dropped;
};

int ring_init(void);
void ring_exit(void);
void ring_reset(void);

int ring_push_record(uint16_t cpu, const struct ktrace_record_hdr *hdr,
	const uint64_t *reg_vals, uint32_t reg_count);
int ring_drain_to_user(void *user_buf, uint32_t user_buf_size,
	uint32_t *out_written, uint32_t *out_dropped);
uint64_t ring_dropped_total(void);

#endif

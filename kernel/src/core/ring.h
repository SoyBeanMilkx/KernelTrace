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
#ifdef KTRACE_RELEASE_CANDIDATE
	uint64_t dropped;
	uint64_t read_pos __attribute__((aligned(64)));
#else
	uint64_t read_pos;
	uint64_t dropped;
#endif
	uint64_t drained_dropped;
#ifdef KTRACE_BENCH_LAYOUT_AB
	uint64_t separate_read_pos __attribute__((aligned(64)));
#endif
};

int ring_init(void);
void ring_exit(void);
void ring_reset(void);
#if defined(KTRACE_BENCH_LAYOUT_AB) || defined(KTRACE_BENCH_READCACHE_AB)
int ring_bench_reset(int32_t target_pid);
#endif
#ifdef KTRACE_BENCH_IRQ_AB
void ring_bench_select_irq_writer(int32_t target_pid);
#endif

/* The caller keeps local IRQs masked from CPU selection through publication. */
int ring_push_record_irqoff(uint16_t cpu, const struct ktrace_record_hdr *hdr,
	const uint64_t *reg_vals, uint32_t reg_count);
int ring_drain_to_user(void *user_buf, uint32_t user_buf_size,
	uint32_t *out_written, uint32_t *out_dropped);
uint64_t ring_dropped_total(void);

#endif

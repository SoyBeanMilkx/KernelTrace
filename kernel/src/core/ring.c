#include "ring.h"

#include <linux/errno.h>
#include <linux/string.h>
#if defined(KTRACE_BENCH_IRQ_AB) || defined(KTRACE_BENCH_LAYOUT_AB) || defined(KTRACE_BENCH_READCACHE_AB)
#include <log.h>
#endif

#include "kapi/kapi.h"

#if defined(KTRACE_BENCH_LAYOUT_AB) || defined(KTRACE_BENCH_CODEGEN) || defined(KTRACE_RELEASE_CANDIDATE)
/* vmalloc supplies a page-aligned base independently of the KPM loader. */
static struct kt_cpu_ring *g_rings;
#else
static struct kt_cpu_ring g_rings[KTRACE_MAX_CPUS];
#endif
#ifdef KTRACE_BENCH_LAYOUT_AB
#define KT_RING_BENCH_LABEL "layout-ab"
#define KT_RING_OFFSET(field) __builtin_offsetof(struct kt_cpu_ring, field)
_Static_assert(KT_RING_OFFSET(write_pos) == 8 && KT_RING_OFFSET(read_pos) == 16 &&
	KT_RING_OFFSET(separate_read_pos) == 64 && sizeof(struct kt_cpu_ring) == 128,
	"Invalid layout for the 64-byte cache-line experiment");
static uint32_t g_read_pos_offset = KT_RING_OFFSET(read_pos);
#elif defined(KTRACE_BENCH_CODEGEN)
_Static_assert(sizeof(struct kt_cpu_ring) == 40, "codegen arms require the compact ring");
#elif defined(KTRACE_RELEASE_CANDIDATE)
_Static_assert(__builtin_offsetof(struct kt_cpu_ring, write_pos) == 8 &&
	__builtin_offsetof(struct kt_cpu_ring, read_pos) == 64 && sizeof(struct kt_cpu_ring) == 128,
	"release ring cursors must occupy separate cache lines");
#endif
static uint32_t g_drain_busy;
static uint32_t g_ring_ready;
static uint32_t g_drain_cursor;

static inline uint64_t *ring_read_pos(struct kt_cpu_ring *r) {
#ifdef KTRACE_BENCH_LAYOUT_AB
	uint32_t offset = __atomic_load_n(&g_read_pos_offset, __ATOMIC_RELAXED);
	return (uint64_t *)((uint8_t *)r + offset);
#else
	return &r->read_pos;
#endif
}

#ifdef KTRACE_BENCH_READCACHE_AB
#define KT_RING_BENCH_LABEL "readcache-ab"
/* Each buffer is page-aligned. Its extra word belongs only to this ring's producer. */
static inline uint64_t *producer_read_cache(struct kt_cpu_ring *r) {
	return (uint64_t *)(r->data + KTRACE_RING_CPU_BYTES);
}

static int has_space_eager(struct kt_cpu_ring *r, uint64_t w, uint32_t len) {
	uint64_t rd = __atomic_load_n(&r->read_pos, __ATOMIC_ACQUIRE);
	return w - rd <= KTRACE_RING_CPU_BYTES - len;
}

static int has_space_cached(struct kt_cpu_ring *r, uint64_t w, uint32_t len) {
	uint64_t *cache = producer_read_cache(r);
	uint64_t max_used = KTRACE_RING_CPU_BYTES - len;
	if (w - *cache <= max_used)
		return 1;
	/* A stale cursor only underestimates free space. Refresh before reporting full. */
	uint64_t rd = __atomic_load_n(&r->read_pos, __ATOMIC_ACQUIRE);
	*cache = rd;
	return w - rd <= max_used;
}

static __typeof__(&has_space_eager) g_has_space = has_space_eager;
#endif

static void ring_write_bytes(struct kt_cpu_ring *r, uint64_t pos,
	const void *src, uint32_t len) {
	uint32_t idx = (uint32_t)(pos & KT_RING_MASK);
	uint32_t first = KTRACE_RING_CPU_BYTES - idx;

	if (first >= len) {
		memcpy(r->data + idx, src, len);
	} else {
		memcpy(r->data + idx, src, first);
		memcpy(r->data, (const uint8_t *)src + first, len - first);
	}
}

static void ring_read_bytes(const struct kt_cpu_ring *r, uint64_t pos,
	void *dst, uint32_t len) {
	uint32_t idx = (uint32_t)(pos & KT_RING_MASK);
	uint32_t first = KTRACE_RING_CPU_BYTES - idx;

	if (first >= len) {
		memcpy(dst, r->data + idx, len);
	} else {
		memcpy(dst, r->data + idx, first);
		memcpy((uint8_t *)dst + first, r->data, len - first);
	}
}

static int ring_copy_chunk_to_user(const struct kt_cpu_ring *r, uint64_t pos,
	uint8_t *user_dst, uint32_t len) {
	uint32_t idx = (uint32_t)(pos & KT_RING_MASK);
	uint32_t first = KTRACE_RING_CPU_BYTES - idx;

	if (first >= len) {
		if (kapi_copy_to_user_bytes(user_dst, r->data + idx, (int)len) != (int)len)
			return -EFAULT;
		return 0;
	}

	if (kapi_copy_to_user_bytes(user_dst, r->data + idx, (int)first) != (int)first)
		return -EFAULT;
	if (kapi_copy_to_user_bytes(user_dst + first, r->data,
		(int)(len - first)) != (int)(len - first))
		return -EFAULT;
	return 0;
}

int ring_init(void) {
	uint32_t i;
	unsigned long allocation_bytes = KTRACE_RING_CPU_BYTES;
#ifdef KTRACE_BENCH_READCACHE_AB
	allocation_bytes += sizeof(uint64_t);
#endif

#if defined(KTRACE_BENCH_LAYOUT_AB) || defined(KTRACE_BENCH_CODEGEN) || defined(KTRACE_RELEASE_CANDIDATE)
	g_rings = kapi_vzalloc(KTRACE_MAX_CPUS * sizeof(*g_rings));
	if (!g_rings)
		return -ENOMEM;
#else
	memset(g_rings, 0, sizeof(g_rings));
#endif
	g_drain_busy = 0;
	g_ring_ready = 0;
	g_drain_cursor = 0;

	for (i = 0; i < KTRACE_MAX_CPUS; i++) {
		g_rings[i].data = kapi_vzalloc(allocation_bytes);
		if (!g_rings[i].data) {
			ring_exit();
			return -ENOMEM;
		}
	}
	__atomic_store_n(&g_ring_ready, 1u, __ATOMIC_RELEASE);
	return 0;
}

void ring_exit(void) {
	uint32_t i;

	__atomic_store_n(&g_ring_ready, 0u, __ATOMIC_RELEASE);
	while (__atomic_load_n(&g_drain_busy, __ATOMIC_ACQUIRE))
		__atomic_signal_fence(__ATOMIC_ACQUIRE);

#if defined(KTRACE_BENCH_LAYOUT_AB) || defined(KTRACE_BENCH_CODEGEN) || defined(KTRACE_RELEASE_CANDIDATE)
	if (!g_rings)
		return;
#endif
	for (i = 0; i < KTRACE_MAX_CPUS; i++) {
		if (g_rings[i].data) {
			kapi_vfree(g_rings[i].data);
			g_rings[i].data = 0;
		}
		g_rings[i].write_pos = 0;
		g_rings[i].read_pos = 0;
		g_rings[i].dropped = 0;
		g_rings[i].drained_dropped = 0;
	}
#if defined(KTRACE_BENCH_LAYOUT_AB) || defined(KTRACE_BENCH_CODEGEN) || defined(KTRACE_RELEASE_CANDIDATE)
	kapi_vfree(g_rings);
	g_rings = 0;
#endif
}

void ring_reset(void) {
	uint32_t i;

	g_drain_cursor = 0;
	for (i = 0; i < KTRACE_MAX_CPUS; i++) {
		__atomic_store_n(ring_read_pos(&g_rings[i]), 0, __ATOMIC_RELEASE);
		__atomic_store_n(&g_rings[i].write_pos, 0, __ATOMIC_RELEASE);
		__atomic_store_n(&g_rings[i].dropped, 0, __ATOMIC_RELEASE);
		g_rings[i].drained_dropped = 0;
#ifdef KTRACE_BENCH_READCACHE_AB
		*producer_read_cache(&g_rings[i]) = 0;
#endif
	}
}

#if defined(KTRACE_BENCH_LAYOUT_AB) || defined(KTRACE_BENCH_READCACHE_AB)
int ring_bench_reset(int32_t target_pid) {
	static const char order[] = "ABBABAAB";
	static uint32_t session;
	if (__atomic_exchange_n(&g_drain_busy, 1u, __ATOMIC_ACQ_REL))
		return -EBUSY;
	uint32_t index = session++;
	char mode = order[index % (sizeof(order) - 1u)];
#ifdef KTRACE_BENCH_LAYOUT_AB
	uint32_t offset = mode == 'A' ? KT_RING_OFFSET(read_pos) : KT_RING_OFFSET(separate_read_pos);
	__atomic_store_n(&g_read_pos_offset, offset, __ATOMIC_RELEASE);
#else
	__atomic_store_n(&g_has_space, mode == 'A' ? has_space_eager : has_space_cached, __ATOMIC_RELEASE);
#endif
	ring_reset();
	__atomic_store_n(&g_drain_busy, 0u, __ATOMIC_RELEASE);
	logi(KT_RING_BENCH_LABEL " session=%u pid=%d mode=%c\n", index + 1u, target_pid, mode);
	return 0;
}
#endif

static inline __attribute__((always_inline)) int publish_record(uint16_t cpu,
	const struct ktrace_record_hdr *hdr, const uint64_t *reg_vals, uint32_t reg_count,
	int nested_irq) {
	struct kt_cpu_ring *r;
	uint32_t payload_bytes;
	uint32_t rec_len;
	uint64_t w;
	uint64_t irq_flags = 0;

	if (!__atomic_load_n(&g_ring_ready, __ATOMIC_ACQUIRE))
		return -ENODEV;
	if (!hdr || cpu >= KTRACE_MAX_CPUS || reg_count > KTRACE_REG_COUNT)
		return -EINVAL;

	r = &g_rings[cpu];
	if (!r->data)
		return -ENODEV;

	payload_bytes = reg_count * (uint32_t)sizeof(uint64_t);
	rec_len = (uint32_t)sizeof(*hdr) + payload_bytes;

	if (nested_irq)
		irq_flags = kapi_irq_save();
	w = __atomic_load_n(&r->write_pos, __ATOMIC_RELAXED);
#ifdef KTRACE_BENCH_READCACHE_AB
	int full = !__atomic_load_n(&g_has_space, __ATOMIC_RELAXED)(r, w, rec_len);
#else
	uint64_t rd = __atomic_load_n(ring_read_pos(r), __ATOMIC_ACQUIRE);
	int full = KTRACE_RING_CPU_BYTES - (w - rd) < rec_len;
#endif
	if (full) {
		__atomic_add_fetch(&r->dropped, 1, __ATOMIC_RELAXED);
		if (nested_irq)
			kapi_irq_restore(irq_flags);
		return -ENOSPC;
	}

	ring_write_bytes(r, w, hdr, (uint32_t)sizeof(*hdr));
	if (payload_bytes)
		ring_write_bytes(r, w + sizeof(*hdr), reg_vals, payload_bytes);

	__atomic_store_n(&r->write_pos, w + rec_len, __ATOMIC_RELEASE);
	if (nested_irq)
		kapi_irq_restore(irq_flags);
	return 0;
}

#ifdef KTRACE_BENCH_IRQ_AB
static int publish_nested(uint16_t cpu, const struct ktrace_record_hdr *hdr,
	const uint64_t *vals, uint32_t count) {
	return publish_record(cpu, hdr, vals, count, 1);
}

static int publish_single(uint16_t cpu, const struct ktrace_record_hdr *hdr,
	const uint64_t *vals, uint32_t count) {
	return publish_record(cpu, hdr, vals, count, 0);
}

static __typeof__(&publish_single) g_bench_writer = publish_single;
static uint32_t g_bench_session;

void ring_bench_select_irq_writer(int32_t target_pid) {
	static const char order[] = "ABBABAAB";
	uint32_t index = __atomic_fetch_add(&g_bench_session, 1u, __ATOMIC_RELAXED);
	char mode = order[index % (sizeof(order) - 1u)];
	__atomic_store_n(&g_bench_writer, mode == 'A' ? publish_nested : publish_single,
		__ATOMIC_RELEASE);
	logi("irq-ab session=%u pid=%d mode=%c\n", index + 1u, target_pid, mode);
}
#endif

int ring_push_record_irqoff(uint16_t cpu, const struct ktrace_record_hdr *hdr,
	const uint64_t *vals, uint32_t count) {
#ifdef KTRACE_BENCH_IRQ_AB
	return __atomic_load_n(&g_bench_writer, __ATOMIC_RELAXED)(cpu, hdr, vals, count);
#elif defined(KTRACE_BENCH_OUTERIRQ_AB)
	/* Both arms take the publication guard before selecting this CPU. */
	return publish_record(cpu, hdr, vals, count, 0);
#elif defined(KTRACE_RELEASE_CANDIDATE) || defined(KTRACE_BENCH_REGS_AB) || defined(KTRACE_BENCH_REGINPUT_AB) || defined(KTRACE_BENCH_CPUID_AB) || defined(KTRACE_BENCH_STEPCOUNT_AB) || defined(KTRACE_BENCH_HOOKCOUNT_AB) || defined(KTRACE_BENCH_SLOTCACHE_AB) || defined(KTRACE_BENCH_SLOTMETA_AB) || defined(KTRACE_BENCH_INSNCACHE_AB) || defined(KTRACE_BENCH_SCHED_AB) || defined(KTRACE_BENCH_LAYOUT_AB) || defined(KTRACE_BENCH_READCACHE_AB) || defined(KTRACE_BENCH_CODEGEN)
	/* Keep the main-branch IRQ policy when testing a different variable. */
	return publish_record(cpu, hdr, vals, count, 1);
#else
	return publish_record(cpu, hdr, vals, count, 0);
#endif
}

int ring_drain_to_user(void *user_buf, uint32_t user_buf_size,
	uint32_t *out_written, uint32_t *out_dropped) {
	uint32_t written = 0;
	uint32_t dropped_delta = 0;
	uint32_t start_cpu;
	uint32_t i;
	int rc = 0;

	if (out_written)
		*out_written = 0;
	if (out_dropped)
		*out_dropped = 0;

	if (!__atomic_load_n(&g_ring_ready, __ATOMIC_ACQUIRE))
		return -ENODEV;
	if (!user_buf || user_buf_size < sizeof(struct ktrace_record_hdr))
		return -EINVAL;
	if (__atomic_exchange_n(&g_drain_busy, 1u, __ATOMIC_ACQ_REL))
		return -EBUSY;

	start_cpu = g_drain_cursor;
	for (i = 0; i < KTRACE_MAX_CPUS; i++) {
		uint32_t cpu = (start_cpu + i) & (KTRACE_MAX_CPUS - 1u);
		struct kt_cpu_ring *r = &g_rings[cpu];
		uint64_t *read_pos = ring_read_pos(r);
		uint64_t d;
		uint64_t rd;
		uint64_t w;
		uint64_t scan;
		uint32_t chunk = 0;
		uint32_t space;
		int corrupt = 0;

		if (!r->data)
			continue;

		d = __atomic_load_n(&r->dropped, __ATOMIC_RELAXED);
		if (d > r->drained_dropped) {
			uint64_t delta = d - r->drained_dropped;
			dropped_delta += (delta > 0xffffffffu) ? 0xffffffffu : (uint32_t)delta;
			r->drained_dropped = d;
		}

		rd = __atomic_load_n(read_pos, __ATOMIC_RELAXED);
		w = __atomic_load_n(&r->write_pos, __ATOMIC_ACQUIRE);
		space = user_buf_size - written;
		if (w <= rd || space < sizeof(struct ktrace_record_hdr))
			continue;

		if (w - rd <= (uint64_t)space && w - rd <= KTRACE_RING_CPU_BYTES) {
			chunk = (uint32_t)(w - rd);
		} else {
			scan = rd;
			while (scan + sizeof(struct ktrace_record_hdr) <= w) {
				struct ktrace_record_hdr hdr;
				uint32_t reg_count;
				uint32_t rec_len;

				ring_read_bytes(r, scan, &hdr, (uint32_t)sizeof(hdr));
				reg_count = (uint32_t)__builtin_popcountll(hdr.reg_mask);
				if (reg_count > KTRACE_REG_COUNT) {
					corrupt = 1;
					break;
				}
				rec_len = (uint32_t)sizeof(hdr) + reg_count * (uint32_t)sizeof(uint64_t);
				if (scan + rec_len > w || chunk + rec_len > space)
					break;
				scan += rec_len;
				chunk += rec_len;
			}
		}

		if (chunk > 0) {
			rc = ring_copy_chunk_to_user(r, rd, (uint8_t *)user_buf + written, chunk);
			if (rc)
				goto done;
			written += chunk;
			__atomic_store_n(read_pos, rd + chunk, __ATOMIC_RELEASE);
		}

		if (corrupt)
			__atomic_store_n(read_pos, w, __ATOMIC_RELEASE);

		if (user_buf_size - written < KT_MAX_REC_BYTES) {
			g_drain_cursor = (cpu + 1u) & (KTRACE_MAX_CPUS - 1u);
			break;
		}
	}

done:
	__atomic_store_n(&g_drain_busy, 0u, __ATOMIC_RELEASE);
	if (out_written)
		*out_written = written;
	if (out_dropped)
		*out_dropped = dropped_delta;
	return rc;
}

uint64_t ring_dropped_total(void) {
	uint64_t total = 0;
	uint32_t i;

	for (i = 0; i < KTRACE_MAX_CPUS; i++)
		total += __atomic_load_n(&g_rings[i].dropped, __ATOMIC_RELAXED);
	return total;
}

#include "ring.h"

#include <linux/errno.h>
#include <linux/string.h>

#include "kapi/kapi.h"

static struct kt_cpu_ring *g_rings;
_Static_assert(__builtin_offsetof(struct kt_cpu_ring, write_pos) == 8 &&
	__builtin_offsetof(struct kt_cpu_ring, read_pos) == 64 &&
	sizeof(struct kt_cpu_ring) == 128, "ring cursor cache-line layout");
static uint32_t g_drain_busy;
static uint32_t g_ring_ready;
static uint32_t g_drain_cursor;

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

	g_rings = kapi_vzalloc(KT_MAX_CPU_MAP * sizeof(*g_rings));
	if (!g_rings)
		return -ENOMEM;
	g_drain_busy = 0;
	g_ring_ready = 0;
	g_drain_cursor = 0;

	for (i = 0; i < KT_MAX_CPU_MAP; i++) {
		g_rings[i].data = kapi_vzalloc(KTRACE_RING_CPU_BYTES);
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

	if (!g_rings)
		return;
	for (i = 0; i < KT_MAX_CPU_MAP; i++) {
		if (g_rings[i].data) {
			kapi_vfree(g_rings[i].data);
			g_rings[i].data = 0;
		}
		g_rings[i].write_pos = 0;
		g_rings[i].read_pos = 0;
		g_rings[i].dropped = 0;
		g_rings[i].drained_dropped = 0;
	}
	kapi_vfree(g_rings);
	g_rings = 0;
}

int ring_reset(void) {
	uint32_t i;

	if (__atomic_exchange_n(&g_drain_busy, 1u, __ATOMIC_ACQ_REL))
		return -EBUSY;

	g_drain_cursor = 0;
	for (i = 0; i < KT_MAX_CPU_MAP; i++) {
		__atomic_store_n(&g_rings[i].read_pos, 0, __ATOMIC_RELEASE);
		__atomic_store_n(&g_rings[i].write_pos, 0, __ATOMIC_RELEASE);
		__atomic_store_n(&g_rings[i].dropped, 0, __ATOMIC_RELEASE);
		g_rings[i].drained_dropped = 0;
	}
	__atomic_store_n(&g_drain_busy, 0u, __ATOMIC_RELEASE);
	return 0;
}

int ring_push_record(uint16_t cpu, const struct ktrace_record_hdr *hdr,
	const uint64_t *reg_vals, uint32_t reg_count) {
	struct kt_cpu_ring *r;
	uint32_t payload_bytes;
	uint32_t rec_len;
	uint64_t irq_flags;
	uint64_t w;
	uint64_t rd;

	if (!__atomic_load_n(&g_ring_ready, __ATOMIC_ACQUIRE))
		return -ENODEV;
	if (!hdr || cpu >= KT_MAX_CPU_MAP || reg_count > KTRACE_REG_COUNT)
		return -EINVAL;

	r = &g_rings[cpu];
	if (!r->data)
		return -ENODEV;

	payload_bytes = reg_count * (uint32_t)sizeof(uint64_t);
	rec_len = (uint32_t)sizeof(*hdr) + payload_bytes;

	irq_flags = kapi_irq_save();
	w = __atomic_load_n(&r->write_pos, __ATOMIC_RELAXED);
	rd = __atomic_load_n(&r->read_pos, __ATOMIC_ACQUIRE);
	if (KTRACE_RING_CPU_BYTES - (w - rd) < rec_len) {
		__atomic_add_fetch(&r->dropped, 1, __ATOMIC_RELAXED);
		kapi_irq_restore(irq_flags);
		return -ENOSPC;
	}

	ring_write_bytes(r, w, hdr, (uint32_t)sizeof(*hdr));
	if (payload_bytes)
		ring_write_bytes(r, w + sizeof(*hdr), reg_vals, payload_bytes);

	__atomic_store_n(&r->write_pos, w + rec_len, __ATOMIC_RELEASE);
	kapi_irq_restore(irq_flags);
	return 0;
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
	for (i = 0; i < KT_MAX_CPU_MAP; i++) {
		uint32_t cpu = (start_cpu + i) & (KT_MAX_CPU_MAP - 1u);
		struct kt_cpu_ring *r = &g_rings[cpu];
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

		rd = __atomic_load_n(&r->read_pos, __ATOMIC_RELAXED);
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
			__atomic_store_n(&r->read_pos, rd + chunk, __ATOMIC_RELEASE);
		}

		if (corrupt)
			__atomic_store_n(&r->read_pos, w, __ATOMIC_RELEASE);

		if (user_buf_size - written < KT_MAX_REC_BYTES) {
			g_drain_cursor = (cpu + 1u) & (KT_MAX_CPU_MAP - 1u);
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

	for (i = 0; i < KT_MAX_CPU_MAP; i++)
		total += __atomic_load_n(&g_rings[i].dropped, __ATOMIC_RELAXED);
	return total;
}

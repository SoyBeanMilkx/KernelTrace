#include "snap.h"

#include <asm/ptrace.h>
#include <linux/errno.h>
#include <linux/string.h>

#include "kapi/kapi.h"
#include "ring.h"
#include "session.h"

static inline uint64_t untag_va(uint64_t va) {
	return va & 0x00ffffffffffffffULL;
}

static inline int is_user_ptr(uint64_t va) {
	uint64_t raw = untag_va(va);

	return raw >= 0x10000ULL && raw < 0x0001000000000000ULL;
}

static uint32_t hash_bytes(const uint8_t *buf, uint32_t len) {
	uint32_t h = 2166136261u;
	uint32_t i;

	for (i = 0; i < len; i++) {
		h ^= buf[i];
		h *= 16777619u;
	}
	return h;
}

static uint32_t read_user_page_safe(uint64_t va, uint8_t *dst, uint32_t max_len) {
	uint32_t page_rem;
	uint32_t first;

	if (!max_len || !is_user_ptr(va))
		return 0;

	page_rem = KT_SNAP_PAGE_SIZE - (uint32_t)(va & (KT_SNAP_PAGE_SIZE - 1u));
	first = max_len < page_rem ? max_len : page_rem;
	if (kapi_read_user_nofault(va, dst, first) != 0)
		return 0;
	if (first == max_len)
		return first;
	if (kapi_read_user_nofault(va + first, dst + first, max_len - first) != 0)
		return first;
	return max_len;
}

static int cache_is_hit(const struct kt_snap_state *state, uint64_t va,
	uint32_t len, uint32_t hash) {
	uint32_t i;

	for (i = 0; i < KT_SNAP_CACHE_SLOTS; i++) {
		const struct kt_snap_cache_entry *e = &state->cache[i];
		if (e->valid && e->va == va && e->len == (uint16_t)len &&
		    e->hash == hash && state->cur_step >= e->last_step &&
		    state->cur_step - e->last_step < KT_SNAP_CACHE_TTL_STEPS)
			return 1;
	}
	return 0;
}

static void cache_put(struct kt_snap_state *state, uint64_t va,
	uint32_t len, uint32_t hash) {
	uint32_t i;
	uint32_t slot;

	for (i = 0; i < KT_SNAP_CACHE_SLOTS; i++) {
		struct kt_snap_cache_entry *e = &state->cache[i];
		if (e->valid && e->va == va) {
			e->last_step = state->cur_step;
			e->len = (uint16_t)len;
			e->hash = hash;
			return;
		}
	}

	slot = state->cache_cursor++ & (KT_SNAP_CACHE_SLOTS - 1u);
	state->cache[slot].va = va;
	state->cache[slot].last_step = state->cur_step;
	state->cache[slot].hash = hash;
	state->cache[slot].len = (uint16_t)len;
	state->cache[slot].valid = 1u;
}

static int emit_chunk(uint32_t tid, uint32_t invocation_id, uint64_t va,
	const uint8_t *data, uint32_t len) {
	uint64_t vals[KT_SNAP_MAX_BYTES / 8u];
	uint32_t words;
	uint64_t irq_flags;
	uint16_t cpu;
	struct ktrace_record_hdr hdr;
	int push_rc;

	if (!len || len > KT_SNAP_MAX_BYTES)
		return -EINVAL;

	words = (len + 7u) / 8u;
	vals[words - 1u] = 0;
	memcpy(vals, data, len);

	irq_flags = kapi_irq_save();
	cpu = kapi_cpu_id();
	hdr.timestamp = kapi_timestamp();
	hdr.pc = va;
	hdr.reg_mask = (1ULL << words) - 1ULL;
	hdr.tid = tid;
	hdr.insn = len;
	hdr.cpu = cpu;
	hdr.flags = KTRACE_REC_MEM_SNAP;
	hdr.invocation_id = invocation_id;
	push_rc = ring_try_push_irqoff(cpu, &hdr, vals, words);
	kapi_irq_restore(irq_flags);

	if (__builtin_expect(push_rc == -ENOSPC, 0)) {
		uint32_t need = (uint32_t)sizeof(hdr) + words * (uint32_t)sizeof(uint64_t);
		uint64_t max_wait_ms = (irq_flags & KT_DAIF_IRQ_MASK) ?
			KT_RING_WAIT_IRQOFF_MS : KT_RING_WAIT_MAX_MS;
		uint32_t tries;

		for (tries = 0; tries < KT_RING_RETRY_LIMIT; tries++) {
			uint64_t f;

			if (!ring_wait_space(cpu, need, max_wait_ms, session_running))
				break;
			f = kapi_irq_save();
			cpu = kapi_cpu_id();
			hdr.cpu = cpu;
			hdr.timestamp = kapi_timestamp();
			push_rc = ring_try_push_irqoff(cpu, &hdr, vals, words);
			kapi_irq_restore(f);
			if (push_rc != -ENOSPC)
				break;
		}
		if (push_rc == -ENOSPC) {
			uint64_t f = kapi_irq_save();
			ring_account_drop_irqoff(cpu, hdr.flags);
			kapi_irq_restore(f);
		}
	}
	return push_rc;
}

static void emit_cached(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t va, const uint8_t *data,
	uint32_t len, int force_emit) {
	uint32_t off = 0;

	if (!len)
		return;
	while (off < len) {
		uint32_t chunk = len - off;
		uint32_t h;
		if (chunk > KT_SNAP_MAX_BYTES)
			chunk = KT_SNAP_MAX_BYTES;
		h = hash_bytes(data + off, chunk);
		if (force_emit || !cache_is_hit(state, va + off, chunk, h)) {
			if (emit_chunk(tid, invocation_id, va + off, data + off, chunk) == 0)
				cache_put(state, va + off, chunk, h);
		}
		off += chunk;
	}
}

static int is_string_byte(uint8_t b) {
	if (b >= 0x20u && b <= 0x7eu)
		return 1;
	if (b == '\t' || b == '\n' || b == '\r')
		return 1;
	if (b >= 0x80u && b <= 0xf4u)
		return 1;
	return 0;
}

static uint32_t detect_cstring_len(const uint8_t *buf, uint32_t avail) {
	uint32_t i;

	for (i = 0; i < avail; i++) {
		if (buf[i] == 0)
			return i > 0 ? i + 1u : 0u;
		if (!is_string_byte(buf[i]))
			return 0u;
	}
	return avail == KT_SNAP_MAX_BYTES ? avail : 0u;
}

static void capture_explicit_cstring(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t va, int force_emit) {
	uint8_t buf[KT_SNAP_MAX_BYTES];
	uint32_t avail;
	uint32_t i;

	avail = read_user_page_safe(va, buf, sizeof(buf));
	if (!avail)
		return;
	for (i = 0; i < avail; i++) {
		if (buf[i] == 0) {
			emit_cached(state, tid, invocation_id, va, buf, i + 1u, force_emit);
			return;
		}
	}
	emit_cached(state, tid, invocation_id, va, buf, avail, force_emit);
}

static void capture_raw(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t va, uint64_t req_len,
	uint32_t max_cap, int force_emit) {
	uint8_t buf[KT_SNAP_MAX_BYTES];
	uint32_t want;
	uint32_t avail;

	if (!req_len || !max_cap)
		return;
	if (max_cap > KT_SNAP_MAX_BYTES)
		max_cap = KT_SNAP_MAX_BYTES;
	want = req_len > max_cap ? max_cap : (uint32_t)req_len;
	avail = read_user_page_safe(va, buf, want);
	if (avail)
		emit_cached(state, tid, invocation_id, va, buf, avail, force_emit);
}

static int probe_va_fast(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t va, uint32_t cfg_flags,
	int force_emit, uint32_t *out_hash) {
	uint8_t buf[KT_SNAP_MAX_BYTES];
	uint32_t avail;
	uint32_t i;
	uint32_t slen = 0;

	if (!is_user_ptr(va))
		return 0;
	avail = read_user_page_safe(va, buf, KT_SNAP_PEEK_BYTES);
	if (!avail)
		return 0;
	if (out_hash)
		*out_hash = hash_bytes(buf, avail);

	for (i = 0; i < avail; i++) {
		if (buf[i] == 0) {
			if (i > 0)
				slen = i + 1u;
			break;
		}
		if (!is_string_byte(buf[i]))
			break;
	}

	if (i == avail && avail == KT_SNAP_PEEK_BYTES) {
		uint32_t more = read_user_page_safe(va + KT_SNAP_PEEK_BYTES,
			buf + KT_SNAP_PEEK_BYTES, KT_SNAP_MAX_BYTES - KT_SNAP_PEEK_BYTES);
		slen = detect_cstring_len(buf, avail + more);
		avail += more;
	}

	if (slen) {
		emit_cached(state, tid, invocation_id, va, buf, slen, force_emit);
	} else if (cfg_flags & KTRACE_CFG_SNAP_RAW) {
		if (avail < KT_SNAP_RAW_BYTES) {
			uint32_t more = read_user_page_safe(va + avail,
				buf + avail, KT_SNAP_RAW_BYTES - avail);
			avail += more;
		}
		emit_cached(state, tid, invocation_id, va, buf,
			avail < KT_SNAP_RAW_BYTES ? avail : KT_SNAP_RAW_BYTES, force_emit);
	}
	return 1;
}

static void try_register_natives(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t target_pc, const struct pt_regs *regs) {
	uint64_t env_va = regs->regs[0];
	uint64_t table_va = regs->regs[2];
	uint64_t count = regs->regs[3];
	uint64_t vt_va = 0;
	uint64_t slot_fn = 0;
	uint64_t entry[3];
	uint8_t table_buf[KT_SNAP_REG_NATIVES_MAX * 24u];
	uint32_t n;
	uint32_t total_bytes;
	uint32_t avail;
	uint32_t i;

	if (!count || count > 256ULL || !target_pc)
		return;
	if (!is_user_ptr(env_va) || !is_user_ptr(table_va))
		return;
	if (kapi_read_user_u64_nofault(env_va, &vt_va) != 0 || !is_user_ptr(vt_va))
		return;
	if (kapi_read_user_u64_nofault(vt_va + KT_SNAP_REG_NATIVES_SLOT * 8ULL,
		&slot_fn) != 0)
		return;
	if (untag_va(slot_fn) != untag_va(target_pc))
		return;

	n = count > KT_SNAP_REG_NATIVES_MAX ? KT_SNAP_REG_NATIVES_MAX : (uint32_t)count;
	total_bytes = n * 24u;
	avail = read_user_page_safe(table_va, table_buf, total_bytes);
	if (avail < 24u)
		return;
	n = avail / 24u;
	emit_cached(state, tid, invocation_id, table_va, table_buf, n * 24u, 1);

	for (i = 0; i < n; i++) {
		memcpy(entry, table_buf + i * 24u, sizeof(entry));
		if (is_user_ptr(entry[0]))
			capture_explicit_cstring(state, tid, invocation_id, entry[0], 1);
		if (is_user_ptr(entry[1]))
			capture_explicit_cstring(state, tid, invocation_id, entry[1], 1);
	}
}

void snap_reset(struct kt_snap_state *state) {
	if (state)
		memset(state, 0, sizeof(*state));
}

void snap_svc_enter(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t step_count, const struct pt_regs *regs,
	uint32_t cfg_flags) {
	uint32_t nr;

	if (!state || !regs || (cfg_flags & KTRACE_CFG_NO_SNAP))
		return;

	state->cur_step = step_count;
	state->svc_nr = 0;
	state->svc_len = 0;
	state->svc_buf_va = 0;
	nr = (uint32_t)regs->regs[8];

	switch (nr) {
	case KT_NR_STATFS:
	case KT_NR_CHDIR:
	case KT_NR_EXECVE:
		capture_explicit_cstring(state, tid, invocation_id, regs->regs[0], 1);
		break;
	case KT_NR_MKDIRAT:
	case KT_NR_UNLINKAT:
	case KT_NR_FACCESSAT:
	case KT_NR_FCHMODAT:
	case KT_NR_OPENAT:
	case KT_NR_NEWFSTATAT:
	case KT_NR_OPENAT2:
	case KT_NR_FACCESSAT2:
		capture_explicit_cstring(state, tid, invocation_id, regs->regs[1], 1);
		break;
	case KT_NR_RENAMEAT:
	case KT_NR_RENAMEAT2:
		capture_explicit_cstring(state, tid, invocation_id, regs->regs[1], 1);
		capture_explicit_cstring(state, tid, invocation_id, regs->regs[3], 1);
		break;
	case KT_NR_READLINKAT:
		capture_explicit_cstring(state, tid, invocation_id, regs->regs[1], 1);
		if (is_user_ptr(regs->regs[2]) && regs->regs[3]) {
			state->svc_nr = nr;
			state->svc_buf_va = regs->regs[2];
			state->svc_len = regs->regs[3] > KT_SNAP_MAX_BYTES ?
				KT_SNAP_MAX_BYTES : (uint32_t)regs->regs[3];
		}
		break;
	case KT_NR_WRITE:
	case KT_NR_PWRITE64:
	case KT_NR_SENDTO:
		capture_raw(state, tid, invocation_id, regs->regs[1], regs->regs[2],
			KT_SNAP_MAX_BYTES, 1);
		break;
	case KT_NR_BIND:
	case KT_NR_CONNECT:
		capture_raw(state, tid, invocation_id, regs->regs[1], regs->regs[2],
			128u, 1);
		break;
	case KT_NR_GETCWD:
		if (is_user_ptr(regs->regs[0]) && regs->regs[1]) {
			state->svc_nr = nr;
			state->svc_buf_va = regs->regs[0];
			state->svc_len = regs->regs[1] > KT_SNAP_MAX_BYTES ?
				KT_SNAP_MAX_BYTES : (uint32_t)regs->regs[1];
		}
		break;
	case KT_NR_READ:
	case KT_NR_PREAD64:
	case KT_NR_RECVFROM:
		if (is_user_ptr(regs->regs[1]) && regs->regs[2]) {
			state->svc_nr = nr;
			state->svc_buf_va = regs->regs[1];
			state->svc_len = regs->regs[2] > KT_SNAP_MAX_BYTES ?
				KT_SNAP_MAX_BYTES : (uint32_t)regs->regs[2];
		}
		break;
	case KT_NR_GETRANDOM:
		if (is_user_ptr(regs->regs[0]) && regs->regs[1]) {
			state->svc_nr = nr;
			state->svc_buf_va = regs->regs[0];
			state->svc_len = regs->regs[1] > KT_SNAP_MAX_BYTES ?
				KT_SNAP_MAX_BYTES : (uint32_t)regs->regs[1];
		}
		break;
	case KT_NR_UNAME:
		if (is_user_ptr(regs->regs[0])) {
			state->svc_nr = nr;
			state->svc_buf_va = regs->regs[0];
			state->svc_len = KT_SNAP_MAX_BYTES;
		}
		break;
	case KT_NR_PRCTL:
		if (regs->regs[0] == KT_PR_SET_NAME) {
			capture_explicit_cstring(state, tid, invocation_id, regs->regs[1], 1);
		} else if (regs->regs[0] == KT_PR_GET_NAME && is_user_ptr(regs->regs[1])) {
			state->svc_nr = nr;
			state->svc_buf_va = regs->regs[1];
			state->svc_len = 16u;
		}
		break;
	default:
		break;
	}
}

void snap_svc_exit(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t step_count, const struct pt_regs *regs,
	uint32_t cfg_flags) {
	int64_t ret;
	uint32_t nr;
	uint32_t cap;
	uint64_t va;
	uint32_t len = 0;

	if (!state || !regs || (cfg_flags & KTRACE_CFG_NO_SNAP))
		return;

	state->cur_step = step_count;

	nr = state->svc_nr;
	cap = state->svc_len;
	va = state->svc_buf_va;
	state->svc_nr = 0;
	state->svc_len = 0;
	state->svc_buf_va = 0;

	if (!nr || !va || !cap)
		return;

	ret = (int64_t)regs->regs[0];
	if (nr == KT_NR_UNAME || nr == KT_NR_PRCTL) {
		if (ret == 0)
			len = cap;
	} else if (ret > 0) {
		len = (uint64_t)ret > cap ? cap : (uint32_t)ret;
	}

	if (len)
		capture_raw(state, tid, invocation_id, va, len, KT_SNAP_MAX_BYTES, 1);
}

void snap_ext_enter(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t step_count, uint64_t target_pc,
	const struct pt_regs *regs, uint32_t cfg_flags) {
	uint32_t i;
	uint32_t saved = 0;

	if (!state || !regs || (cfg_flags & KTRACE_CFG_NO_SNAP))
		return;

	state->cur_step = step_count;
	state->ext_arg_count = 0;
	try_register_natives(state, tid, invocation_id, target_pc, regs);

	for (i = 0; i < KT_SNAP_EXT_ARGS; i++) {
		uint64_t va = regs->regs[i];
		uint32_t h = 0;

		if (!probe_va_fast(state, tid, invocation_id, va, cfg_flags, 0, &h))
			continue;
		state->ext_args[saved] = va;
		state->ext_hashes[saved] = h;
		saved++;
	}
	state->ext_arg_count = saved;
}

void snap_ext_exit(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t step_count, const struct pt_regs *regs,
	uint32_t cfg_flags) {
	uint8_t peek[KT_SNAP_PEEK_BYTES];
	uint64_t ret_va;
	uint32_t count;
	uint32_t i;

	if (!state || !regs || (cfg_flags & KTRACE_CFG_NO_SNAP))
		return;

	state->cur_step = step_count;

	count = state->ext_arg_count;
	state->ext_arg_count = 0;

	ret_va = regs->regs[0];
	probe_va_fast(state, tid, invocation_id, ret_va, cfg_flags, 1, 0);

	for (i = 0; i < count && i < KT_SNAP_EXT_ARGS; i++) {
		uint64_t va = state->ext_args[i];
		uint32_t avail;

		if (!va || va == ret_va)
			continue;
		avail = read_user_page_safe(va, peek, sizeof(peek));
		if (!avail)
			continue;
		if (hash_bytes(peek, avail) != state->ext_hashes[i])
			probe_va_fast(state, tid, invocation_id, va, cfg_flags, 1, 0);
	}
}

#include "decoder.h"

#include <errno.h>
#include <stdlib.h>
#include <string.h>

static const char *reg_name(uint32_t idx, char *buf, size_t buf_sz) {
	if (idx < 31u) {
		snprintf(buf, buf_sz, "x%u", idx);
		return buf;
	}
	if (idx == 31u)
		return "sp";
	return "pstate";
}

static struct kt_thread_reg_state *get_thread_state(struct kt_decoder *dec, uint32_t tid) {
	for (size_t i = 0; i < dec->thread_count; i++) {
		if (dec->threads[i].tid == tid)
			return &dec->threads[i];
	}

	if (dec->thread_count == dec->thread_cap) {
		size_t next_cap = dec->thread_cap ? dec->thread_cap * 2u : 16u;
		struct kt_thread_reg_state *grown = (struct kt_thread_reg_state *)realloc(
			dec->threads, next_cap * sizeof(*grown));
		if (!grown)
			return NULL;
		dec->threads = grown;
		dec->thread_cap = next_cap;
	}

	struct kt_thread_reg_state *st = &dec->threads[dec->thread_count++];
	memset(st, 0, sizeof(*st));
	st->tid = tid;
	return st;
}

int kt_write_file_header(FILE *fp, const struct kt_trace_file_header *hdr) {
	if (!fp || !hdr)
		return -EINVAL;
	if (fwrite(hdr, sizeof(*hdr), 1, fp) != 1)
		return -EIO;
	return 0;
}

int kt_read_file_header(FILE *fp, struct kt_trace_file_header *hdr) {
	if (!fp || !hdr)
		return -EINVAL;
	if (fread(hdr, sizeof(*hdr), 1, fp) != 1)
		return -EIO;
	if (hdr->magic != KTRACE_FILE_MAGIC || hdr->version != KTRACE_FILE_VERSION)
		return -EINVAL;
	return 0;
}

void kt_decoder_init(struct kt_decoder *dec) {
	if (dec)
		memset(dec, 0, sizeof(*dec));
}

void kt_decoder_free(struct kt_decoder *dec) {
	if (!dec)
		return;
	free(dec->threads);
	memset(dec, 0, sizeof(*dec));
}

void kt_decoder_reset(struct kt_decoder *dec) {
	if (!dec)
		return;
	dec->seq = 0;
	dec->thread_count = 0;
}

void kt_decoder_set_module(struct kt_decoder *dec, const char *name, uint64_t base) {
	if (!dec)
		return;
	dec->module_base = base;
	if (name)
		snprintf(dec->module_name, sizeof(dec->module_name), "%s", name);
	else
		dec->module_name[0] = '\0';
}

void kt_decoder_set_full_regs(struct kt_decoder *dec, int enable) {
	if (dec)
		dec->full_regs = enable ? 1 : 0;
}

size_t kt_decoder_decode_buffer(struct kt_decoder *dec,
	const uint8_t *data, size_t size, FILE *out) {
	size_t offset = 0;
	size_t count = 0;

	if (!dec || !data)
		return 0;

	while (offset + sizeof(struct ktrace_record_hdr) <= size) {
		struct ktrace_record_hdr hdr;
		memcpy(&hdr, data + offset, sizeof(hdr));
		offset += sizeof(hdr);

		uint32_t reg_count = (uint32_t)__builtin_popcountll(hdr.reg_mask);
		if (reg_count > KTRACE_REG_COUNT)
			break;
		size_t payload_bytes = (size_t)reg_count * sizeof(uint64_t);
		if (offset + payload_bytes > size)
			break;

		uint64_t vals[KTRACE_REG_COUNT] = {0};
		if (payload_bytes)
			memcpy(vals, data + offset, payload_bytes);
		offset += payload_bytes;

		struct kt_thread_reg_state *state = get_thread_state(dec, hdr.tid);
		if (!state)
			break;

		uint64_t old_regs[KTRACE_REG_COUNT] = {0};
		int had_prev = state->initialized;
		if (had_prev)
			memcpy(old_regs, state->regs, sizeof(old_regs));

		uint32_t val_idx = 0;
		for (uint32_t r = 0; r < KTRACE_REG_COUNT; r++) {
			if (hdr.reg_mask & (1ULL << r))
				state->regs[r] = vals[val_idx++];
		}
		if (hdr.flags & KTRACE_REC_FULL_REGS)
			state->initialized = 1;

		if (out) {
			fprintf(out, "#%llu [tid=%u cpu=%u ts=%llu] pc=0x%016llx",
				(unsigned long long)dec->seq,
				hdr.tid, hdr.cpu,
				(unsigned long long)hdr.timestamp,
				(unsigned long long)hdr.pc);

			if (dec->module_base && hdr.pc >= dec->module_base &&
			    hdr.pc - dec->module_base < 0x10000000ULL) {
				fprintf(out, " (%s+0x%llx)",
					dec->module_name[0] ? dec->module_name : "mod",
					(unsigned long long)(hdr.pc - dec->module_base));
			} else {
				for (uint32_t ri = 0; ri < dec->range_count; ri++) {
					if (hdr.pc >= dec->ranges[ri].start && hdr.pc < dec->ranges[ri].end) {
						fprintf(out, " (anon+0x%llx)",
							(unsigned long long)(hdr.pc - dec->ranges[ri].start));
						break;
					}
				}
			}

			fprintf(out, " insn=0x%08x", hdr.insn);

			if (hdr.flags) {
				int first_f = 1;
				fprintf(out, " [");
				if (hdr.flags & KTRACE_REC_FULL_REGS) {
					fprintf(out, "%sFULL", first_f ? "" : ",");
					first_f = 0;
				}
				if (hdr.flags & KTRACE_REC_ATOMIC_SKIP) {
					fprintf(out, "%sATOMIC", first_f ? "" : ",");
					first_f = 0;
				}
				if (hdr.flags & KTRACE_REC_EXT_RETURN) {
					fprintf(out, "%sEXT_RET", first_f ? "" : ",");
					first_f = 0;
				}
				if (hdr.flags & KTRACE_REC_LOOP_BREAK)
					fprintf(out, "%sLOOP_BRK", first_f ? "" : ",");
				fprintf(out, "]");
			}

			char name_buf[16];
			if (dec->full_regs) {
				fprintf(out, "\n");
				for (uint32_t r = 0; r < KTRACE_REG_COUNT; r++) {
					fprintf(out, "  %-6s=0x%016llx%s",
						reg_name(r, name_buf, sizeof(name_buf)),
						(unsigned long long)state->regs[r],
						((r + 1u) % 4u == 0 || r + 1u == KTRACE_REG_COUNT) ? "\n" : "");
				}
			} else if (hdr.reg_mask) {
				fprintf(out, " |");
				for (uint32_t r = 0; r < KTRACE_REG_COUNT; r++) {
					if (!(hdr.reg_mask & (1ULL << r)))
						continue;
					const char *rn = reg_name(r, name_buf, sizeof(name_buf));
					if (had_prev && !(hdr.flags & KTRACE_REC_FULL_REGS)) {
						fprintf(out, " %s:0x%llx->0x%llx", rn,
							(unsigned long long)old_regs[r],
							(unsigned long long)state->regs[r]);
					} else {
						fprintf(out, " %s=0x%llx", rn,
							(unsigned long long)state->regs[r]);
					}
				}
				fprintf(out, "\n");
			} else {
				fprintf(out, "\n");
			}
		}

		dec->seq++;
		count++;
	}
	return count;
}

struct kt_rec_ref {
	uint64_t ts;
	uint64_t order;
	size_t offset;
	size_t len;
};

static int cmp_rec_ref(const void *a, const void *b) {
	const struct kt_rec_ref *ra = (const struct kt_rec_ref *)a;
	const struct kt_rec_ref *rb = (const struct kt_rec_ref *)b;

	if (ra->ts < rb->ts)
		return -1;
	if (ra->ts > rb->ts)
		return 1;
	if (ra->order < rb->order)
		return -1;
	if (ra->order > rb->order)
		return 1;
	return 0;
}

static int decode_file_stream(struct kt_decoder *dec, FILE *fp, FILE *out, size_t *decoded_count) {
	const size_t buf_size = 256u * 1024u;
	size_t pending = 0;
	uint8_t *buf = (uint8_t *)malloc(buf_size);

	if (!buf)
		return -ENOMEM;

	while (1) {
		size_t got = fread(buf + pending, 1, buf_size - pending, fp);
		size_t total = pending + got;
		if (total == 0)
			break;

		size_t consumed = 0;
		while (consumed + sizeof(struct ktrace_record_hdr) <= total) {
			struct ktrace_record_hdr rhdr;
			memcpy(&rhdr, buf + consumed, sizeof(rhdr));
			uint32_t rcnt = (uint32_t)__builtin_popcountll(rhdr.reg_mask);
			if (rcnt > KTRACE_REG_COUNT)
				break;
			size_t rlen = sizeof(rhdr) + (size_t)rcnt * sizeof(uint64_t);
			if (consumed + rlen > total)
				break;
			consumed += rlen;
		}

		if (consumed > 0) {
			size_t n = kt_decoder_decode_buffer(dec, buf, consumed, out);
			if (decoded_count)
				*decoded_count += n;
		}

		pending = total - consumed;
		if (pending > 0 && consumed > 0)
			memmove(buf, buf + consumed, pending);

		if (got == 0)
			break;
	}

	free(buf);
	return 0;
}

int kt_decoder_decode_file(struct kt_decoder *dec,
	const char *input_path, FILE *out, size_t *decoded_count) {
	struct kt_trace_file_header fhdr;

	if (decoded_count)
		*decoded_count = 0;
	if (!dec || !input_path)
		return -EINVAL;

	FILE *fp = fopen(input_path, "rb");
	if (!fp)
		return -errno;

	int rc = kt_read_file_header(fp, &fhdr);
	if (rc != 0) {
		fclose(fp);
		return rc;
	}

	kt_decoder_reset(dec);
	fhdr.module_name[sizeof(fhdr.module_name) - 1] = '\0';
	kt_decoder_set_module(dec, fhdr.module_name, fhdr.module_base);
	dec->range_count = fhdr.range_count <= KTRACE_MAX_RANGES ? fhdr.range_count : KTRACE_MAX_RANGES;
	memcpy(dec->ranges, fhdr.ranges, dec->range_count * sizeof(dec->ranges[0]));

	long payload_start = ftell(fp);
	long file_end = -1;
	if (payload_start >= 0 && fseek(fp, 0, SEEK_END) == 0) {
		file_end = ftell(fp);
		fseek(fp, payload_start, SEEK_SET);
	}

	size_t payload_len = (file_end > payload_start) ? (size_t)(file_end - payload_start) : 0;
	if (payload_len == 0 || payload_len > 256u * 1024u * 1024u) {
		rc = decode_file_stream(dec, fp, out, decoded_count);
		fclose(fp);
		return rc;
	}

	uint8_t *raw = (uint8_t *)malloc(payload_len);
	if (!raw) {
		rc = decode_file_stream(dec, fp, out, decoded_count);
		fclose(fp);
		return rc;
	}

	size_t read_bytes = fread(raw, 1, payload_len, fp);
	fclose(fp);

	size_t cap = 4096u;
	size_t count = 0;
	struct kt_rec_ref *refs = (struct kt_rec_ref *)malloc(cap * sizeof(*refs));
	if (!refs) {
		size_t n = kt_decoder_decode_buffer(dec, raw, read_bytes, out);
		if (decoded_count)
			*decoded_count = n;
		free(raw);
		return 0;
	}

	size_t off = 0;
	while (off + sizeof(struct ktrace_record_hdr) <= read_bytes) {
		struct ktrace_record_hdr rhdr;
		memcpy(&rhdr, raw + off, sizeof(rhdr));
		uint32_t rcnt = (uint32_t)__builtin_popcountll(rhdr.reg_mask);
		if (rcnt > KTRACE_REG_COUNT)
			break;
		size_t rlen = sizeof(rhdr) + (size_t)rcnt * sizeof(uint64_t);
		if (off + rlen > read_bytes)
			break;

		if (count == cap) {
			size_t next_cap = cap * 2u;
			struct kt_rec_ref *grown = (struct kt_rec_ref *)realloc(
				refs, next_cap * sizeof(*grown));
			if (!grown)
				break;
			refs = grown;
			cap = next_cap;
		}
		refs[count].ts = rhdr.timestamp;
		refs[count].order = count;
		refs[count].offset = off;
		refs[count].len = rlen;
		count++;
		off += rlen;
	}

	if (count > 1)
		qsort(refs, count, sizeof(*refs), cmp_rec_ref);

	for (size_t i = 0; i < count; i++) {
		size_t n = kt_decoder_decode_buffer(dec, raw + refs[i].offset, refs[i].len, out);
		if (decoded_count)
			*decoded_count += n;
	}

	free(refs);
	free(raw);
	return 0;
}

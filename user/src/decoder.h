#ifndef KTRACE_USER_DECODER_H
#define KTRACE_USER_DECODER_H

#include <abi.h>
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

#define KTRACE_FILE_MAGIC 0x4652544Bu
#define KTRACE_FILE_VERSION 1u

struct kt_trace_file_header {
	uint32_t magic;
	uint32_t version;
	int32_t target_pid;
	uint32_t range_count;
	uint64_t module_base;
	uint64_t entry_pc;
	char module_name[128];
	struct ktrace_va_range ranges[KTRACE_MAX_RANGES];
};

struct kt_thread_reg_state {
	uint32_t tid;
	int initialized;
	uint64_t regs[KTRACE_REG_COUNT];
};

struct kt_decoder {
	char module_name[128];
	uint64_t module_base;
	uint32_t range_count;
	struct ktrace_va_range ranges[KTRACE_MAX_RANGES];
	int full_regs;
	uint64_t seq;
	struct kt_thread_reg_state *threads;
	size_t thread_count;
	size_t thread_cap;
};

struct kt_rec_ref {
	uint64_t ts;
	uint64_t order;
	size_t offset;
	size_t len;
};

int kt_write_file_header(FILE *fp, const struct kt_trace_file_header *hdr);
int kt_read_file_header(FILE *fp, struct kt_trace_file_header *hdr);

void kt_decoder_init(struct kt_decoder *dec);
void kt_decoder_free(struct kt_decoder *dec);
void kt_decoder_reset(struct kt_decoder *dec);
void kt_decoder_set_module(struct kt_decoder *dec, const char *name, uint64_t base);
void kt_decoder_set_full_regs(struct kt_decoder *dec, int enable);

size_t kt_decoder_decode_buffer(struct kt_decoder *dec,
	const uint8_t *data, size_t size, FILE *out);
int kt_decoder_decode_file(struct kt_decoder *dec,
	const char *input_path, FILE *out, size_t *decoded_count);

#endif

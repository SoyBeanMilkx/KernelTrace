#ifndef KTRACE_KAPI_BTF_H
#define KTRACE_KAPI_BTF_H

#include <ktypes.h>

#define KT_BTF_MAGIC 0xeb9fu
#define KT_BTF_VERSION 1u
#define KT_BTF_KIND(info) (((info) >> 24) & 0x1fu)
#define KT_BTF_VLEN(info) ((info) & 0xffffu)
#define KT_BTF_KFLAG(info) ((info) >> 31)
#define KT_BTF_MEMBER_OFFSET(val) ((val) & 0x00ffffffu)
#define KT_BTF_MEMBER_BITS(val) ((val) >> 24)
#define KT_BTF_RESOLVE_MAX 16u

enum kt_btf_kind {
	KT_BTF_INT = 1,
	KT_BTF_PTR = 2,
	KT_BTF_ARRAY = 3,
	KT_BTF_STRUCT = 4,
	KT_BTF_UNION = 5,
	KT_BTF_ENUM = 6,
	KT_BTF_FWD = 7,
	KT_BTF_TYPEDEF = 8,
	KT_BTF_VOLATILE = 9,
	KT_BTF_CONST = 10,
	KT_BTF_RESTRICT = 11,
	KT_BTF_FUNC = 12,
	KT_BTF_FUNC_PROTO = 13,
	KT_BTF_VAR = 14,
	KT_BTF_DATASEC = 15,
	KT_BTF_FLOAT = 16,
	KT_BTF_DECL_TAG = 17,
	KT_BTF_TYPE_TAG = 18,
	KT_BTF_ENUM64 = 19,
};

struct kt_btf_header {
	uint16_t magic;
	uint8_t version;
	uint8_t flags;
	uint32_t header_length;
	uint32_t type_offset;
	uint32_t type_length;
	uint32_t string_offset;
	uint32_t string_length;
};

struct kt_btf_type {
	uint32_t name_offset;
	uint32_t info;
	union {
		uint32_t size;
		uint32_t type;
	};
};

struct kt_btf_native_member {
	uint32_t name_offset;
	uint32_t type;
	uint32_t offset;
};

struct kt_btf_array {
	uint32_t type;
	uint32_t index_type;
	uint32_t elements;
};

struct kt_btf_ctx {
	const uint8_t *types;
	const char *strings;
	uint32_t type_length;
	uint32_t string_length;
	uint32_t type_count;
	int ready;
};

int kapi_btf_init(struct kt_btf_ctx *ctx);
void kapi_btf_exit(struct kt_btf_ctx *ctx);
int kapi_btf_field_offset(const struct kt_btf_ctx *ctx,
	const char *struct_name, const char *field_name, int32_t *out_offset);
int kapi_btf_field_path(const struct kt_btf_ctx *ctx,
	const char *struct_name, const char *const *fields,
	uint32_t field_count, int32_t *out_offset);

#endif

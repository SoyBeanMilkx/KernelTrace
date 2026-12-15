#include "btf.h"

#include <kallsyms.h>
#include <linux/errno.h>
#include <linux/string.h>

static uint32_t extra_size(uint32_t kind, uint32_t count) {
	switch (kind) {
	case KT_BTF_INT:
	case KT_BTF_VAR:
	case KT_BTF_DECL_TAG:
		return sizeof(uint32_t);
	case KT_BTF_ARRAY:
		return sizeof(struct kt_btf_array);
	case KT_BTF_STRUCT:
	case KT_BTF_UNION:
		return count * sizeof(struct kt_btf_native_member);
	case KT_BTF_ENUM:
	case KT_BTF_FUNC_PROTO:
		return count * 8u;
	case KT_BTF_DATASEC:
	case KT_BTF_ENUM64:
		return count * 12u;
	default:
		return 0;
	}
}

static const char *btf_string(const struct kt_btf_ctx *ctx, uint32_t offset) {
	if (!offset || offset >= ctx->string_length)
		return 0;
	return ctx->strings + offset;
}

static const struct kt_btf_type *type_by_id(const struct kt_btf_ctx *ctx, uint32_t id) {
	uint32_t cur = 1;
	uint32_t offset = 0;

	if (!id || id > ctx->type_count)
		return 0;
	while (offset + sizeof(struct kt_btf_type) <= ctx->type_length) {
		const struct kt_btf_type *type = (const void *)(ctx->types + offset);
		uint32_t length = sizeof(*type) +
			extra_size(KT_BTF_KIND(type->info), KT_BTF_VLEN(type->info));

		if (cur == id)
			return type;
		if (length > ctx->type_length - offset)
			return 0;
		offset = (offset + length + 3u) & ~3u;
		cur++;
	}
	return 0;
}

static uint32_t resolve_type_id(const struct kt_btf_ctx *ctx, uint32_t id) {
	uint32_t depth;

	for (depth = 0; depth < KT_BTF_RESOLVE_MAX; depth++) {
		const struct kt_btf_type *type = type_by_id(ctx, id);
		uint32_t kind;

		if (!type)
			return 0;
		kind = KT_BTF_KIND(type->info);
		if (kind != KT_BTF_TYPEDEF &&
		    kind != KT_BTF_VOLATILE &&
		    kind != KT_BTF_CONST &&
		    kind != KT_BTF_RESTRICT &&
		    kind != KT_BTF_TYPE_TAG)
			return id;
		id = type->type;
	}
	return 0;
}

static const struct kt_btf_type *find_named_struct(const struct kt_btf_ctx *ctx,
	const char *name) {
	uint32_t offset = 0;

	while (offset + sizeof(struct kt_btf_type) <= ctx->type_length) {
		const struct kt_btf_type *type = (const void *)(ctx->types + offset);
		uint32_t kind = KT_BTF_KIND(type->info);
		uint32_t length = sizeof(*type) + extra_size(kind, KT_BTF_VLEN(type->info));

		if (kind == KT_BTF_STRUCT) {
			const char *type_name = btf_string(ctx, type->name_offset);
			if (type_name && strcmp(type_name, name) == 0)
				return type;
		}
		if (length > ctx->type_length - offset)
			return 0;
		offset = (offset + length + 3u) & ~3u;
	}
	return 0;
}

static int find_member_in_type(const struct kt_btf_ctx *ctx,
	const struct kt_btf_type *type, const char *field_name,
	uint32_t base_offset, uint32_t depth, int32_t *out_offset,
	uint32_t *out_type_id) {
	const struct kt_btf_native_member *members;
	uint32_t vlen;
	uint32_t i;

	if (!type || depth >= 8u)
		return -ENOENT;

	vlen = KT_BTF_VLEN(type->info);
	members = (const void *)(type + 1);

	for (i = 0; i < vlen; i++) {
		uint32_t bits = KT_BTF_KFLAG(type->info) ?
			KT_BTF_MEMBER_OFFSET(members[i].offset) :
			members[i].offset;
		uint32_t bitfield_size = KT_BTF_KFLAG(type->info) ?
			KT_BTF_MEMBER_BITS(members[i].offset) : 0;
		const char *name = btf_string(ctx, members[i].name_offset);

		if (bitfield_size || (bits & 7u))
			continue;

		if (name && strcmp(name, field_name) == 0) {
			*out_offset = (int32_t)(base_offset + bits / 8u);
			if (out_type_id)
				*out_type_id = members[i].type;
			return 0;
		}

		if (!name || !name[0]) {
			uint32_t sub_id = resolve_type_id(ctx, members[i].type);
			const struct kt_btf_type *sub = type_by_id(ctx, sub_id);
			if (sub) {
				uint32_t sub_kind = KT_BTF_KIND(sub->info);
				if (sub_kind == KT_BTF_STRUCT || sub_kind == KT_BTF_UNION) {
					if (find_member_in_type(ctx, sub, field_name,
						base_offset + bits / 8u, depth + 1,
						out_offset, out_type_id) == 0)
						return 0;
				}
			}
		}
	}
	return -ENOENT;
}

int kapi_btf_init(struct kt_btf_ctx *ctx) {
	unsigned long start;
	unsigned long stop;
	const struct kt_btf_header *hdr;
	const uint8_t *bytes;
	uint64_t total;
	uint32_t offset = 0;
	uint32_t count = 0;

	if (!ctx)
		return -EINVAL;

	memset(ctx, 0, sizeof(*ctx));
	start = kallsyms_lookup_name("__start_BTF");
	stop = kallsyms_lookup_name("__stop_BTF");
	if (!start || !stop || stop <= start)
		return -ENOENT;

	bytes = (const uint8_t *)start;
	total = (uint64_t)(stop - start);
	if (total < sizeof(*hdr))
		return -EINVAL;

	hdr = (const struct kt_btf_header *)bytes;
	if (hdr->magic != KT_BTF_MAGIC ||
	    hdr->version != KT_BTF_VERSION ||
	    hdr->header_length < sizeof(*hdr) ||
	    hdr->header_length > total ||
	    hdr->type_offset > total - hdr->header_length ||
	    hdr->type_length > total - hdr->header_length - hdr->type_offset ||
	    hdr->string_offset > total - hdr->header_length ||
	    hdr->string_length > total - hdr->header_length - hdr->string_offset ||
	    !hdr->string_length)
		return -EINVAL;

	ctx->types = bytes + hdr->header_length + hdr->type_offset;
	ctx->strings = (const char *)(bytes + hdr->header_length + hdr->string_offset);
	ctx->type_length = hdr->type_length;
	ctx->string_length = hdr->string_length;
	if (ctx->strings[0] || ctx->strings[ctx->string_length - 1])
		return -EINVAL;

	while (offset + sizeof(struct kt_btf_type) <= ctx->type_length) {
		const struct kt_btf_type *type = (const void *)(ctx->types + offset);
		uint32_t kind = KT_BTF_KIND(type->info);
		uint32_t length;

		if (kind < KT_BTF_INT || kind > KT_BTF_ENUM64)
			return -EINVAL;
		length = sizeof(*type) + extra_size(kind, KT_BTF_VLEN(type->info));
		if (length > ctx->type_length - offset)
			return -EINVAL;
		offset = (offset + length + 3u) & ~3u;
		count++;
	}
	if (offset != ctx->type_length || !count)
		return -EINVAL;

	ctx->type_count = count;
	ctx->ready = 1;
	return 0;
}

void kapi_btf_exit(struct kt_btf_ctx *ctx) {
	if (ctx)
		memset(ctx, 0, sizeof(*ctx));
}

int kapi_btf_field_offset(const struct kt_btf_ctx *ctx,
	const char *struct_name, const char *field_name, int32_t *out_offset) {
	const struct kt_btf_type *type;

	if (!ctx || !ctx->ready || !struct_name || !field_name || !out_offset)
		return -EINVAL;

	type = find_named_struct(ctx, struct_name);
	if (!type)
		return -ENOENT;

	return find_member_in_type(ctx, type, field_name, 0, 0, out_offset, 0);
}

int kapi_btf_field_path(const struct kt_btf_ctx *ctx,
	const char *struct_name, const char *const *fields,
	uint32_t field_count, int32_t *out_offset) {
	const struct kt_btf_type *type;
	int32_t total = 0;
	uint32_t i;

	if (!ctx || !ctx->ready || !struct_name || !fields || !field_count || !out_offset)
		return -EINVAL;

	type = find_named_struct(ctx, struct_name);
	if (!type)
		return -ENOENT;

	for (i = 0; i < field_count; i++) {
		int32_t step_off = 0;
		uint32_t next_id = 0;
		uint32_t kind;

		if (!fields[i])
			return -EINVAL;
		if (find_member_in_type(ctx, type, fields[i], 0, 0, &step_off, &next_id) != 0)
			return -ENOENT;
		total += step_off;
		if (i + 1u < field_count) {
			next_id = resolve_type_id(ctx, next_id);
			type = type_by_id(ctx, next_id);
			if (!type)
				return -ENOENT;
			kind = KT_BTF_KIND(type->info);
			if (kind != KT_BTF_STRUCT && kind != KT_BTF_UNION)
				return -ENOENT;
		}
	}

	*out_offset = total;
	return 0;
}

#ifndef KTRACE_USER_SYMBOLS_H
#define KTRACE_USER_SYMBOLS_H

#include <stddef.h>
#include <stdint.h>

#define KT_KSYM_MAGIC 0x4D59534Bu
#define KT_KSYM_VERSION 1u
#define KT_KSYM_MAX_NAME 64u
#define KT_KSYM_MAX_PATH 512u
#define KT_KSYM_MAX_LIBS 32u
#define KT_KSYM_MAX_SYMTAB_BYTES (64u * 1024u * 1024u)
#define KT_KSYM_MAX_STRTAB_BYTES (32u * 1024u * 1024u)
#define KT_KSYM_MAX_DEBUG_BYTES (64u * 1024u * 1024u)
#define KT_KSYM_DEBUG_PRIO 2u

#define KT_KSYM_DEBUG 1u

struct kt_ksym_header {
	uint32_t magic;
	uint32_t version;
	uint64_t src_size;
	int64_t src_mtime;
	uint32_t sym_count;
	uint32_t strtab_size;
	char so_name[KT_KSYM_MAX_NAME];
};

struct kt_ksym_entry {
	uint32_t offset;
	uint32_t size;
	uint32_t name_off;
	uint32_t flags;
};

struct kt_sym_target {
	char so_name[KT_KSYM_MAX_NAME];
	char path[KT_KSYM_MAX_PATH];
};

struct kt_sym_image {
	const uint8_t *data;
	size_t size;
};

struct kt_sym_raw {
	uint32_t offset;
	uint32_t size;
	uint32_t prio;
	char *name;
};

struct kt_sym_vec {
	struct kt_sym_raw *items;
	uint32_t count;
	uint32_t cap;
	size_t name_bytes;
};

int kt_symbols_default_dir(char *out, size_t out_size);
uint32_t kt_symbols_find_in_maps(const char *maps_text,
	struct kt_sym_target *out, uint32_t max_out);
int kt_symbols_ensure(const char *sym_dir, const char *so_path,
	const char *so_name, uint8_t **out_buf, size_t *out_len);
int kt_symbols_lookup(const uint8_t *blob, size_t len,
	const char *sym_name, uint32_t *out_off);
int kt_symbols_init_system(const char *sym_dir);

#endif

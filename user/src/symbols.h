#ifndef KTRACE_USER_SYMBOLS_H
#define KTRACE_USER_SYMBOLS_H

#include <stddef.h>
#include <stdint.h>

#define KT_KSYM_MAGIC 0x4D59534Bu
#define KT_KSYM_VERSION 1u
#define KT_KSYM_MAX_NAME 64u
#define KT_KSYM_MAX_PATH 512u
#define KT_KSYM_MAX_LIBS 32u

#define KT_ELF_EM_AARCH64 183u
#define KT_ELF_PT_LOAD_SYM 1u
#define KT_ELF_SHT_SYMTAB 2u
#define KT_ELF_SHT_DYNSYM 11u
#define KT_ELF_STT_FUNC 2u
#define KT_ELF_STT_GNU_IFUNC 10u
#define KT_KSYM_MAX_SYMTAB_BYTES (64u * 1024u * 1024u)
#define KT_KSYM_MAX_STRTAB_BYTES (32u * 1024u * 1024u)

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

struct kt_sym_elf64_ehdr {
	uint8_t e_ident[16];
	uint16_t e_type;
	uint16_t e_machine;
	uint32_t e_version;
	uint64_t e_entry;
	uint64_t e_phoff;
	uint64_t e_shoff;
	uint32_t e_flags;
	uint16_t e_ehsize;
	uint16_t e_phentsize;
	uint16_t e_phnum;
	uint16_t e_shentsize;
	uint16_t e_shnum;
	uint16_t e_shstrndx;
};

struct kt_sym_elf64_phdr {
	uint32_t p_type;
	uint32_t p_flags;
	uint64_t p_offset;
	uint64_t p_vaddr;
	uint64_t p_paddr;
	uint64_t p_filesz;
	uint64_t p_memsz;
	uint64_t p_align;
};

struct kt_sym_elf64_shdr {
	uint32_t sh_name;
	uint32_t sh_type;
	uint64_t sh_flags;
	uint64_t sh_addr;
	uint64_t sh_offset;
	uint64_t sh_size;
	uint32_t sh_link;
	uint32_t sh_info;
	uint64_t sh_addralign;
	uint64_t sh_entsize;
};

struct kt_sym_elf64_sym {
	uint32_t st_name;
	uint8_t st_info;
	uint8_t st_other;
	uint16_t st_shndx;
	uint64_t st_value;
	uint64_t st_size;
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

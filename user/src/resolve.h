#ifndef KTRACE_USER_RESOLVE_H
#define KTRACE_USER_RESOLVE_H

#include <abi.h>
#include <stdint.h>

#define KT_ELF_PT_LOAD 1u
#define KT_ELF_PT_DYNAMIC 2u
#define KT_ELF_PF_X 1u
#define KT_ELF_SHT_SYMTAB 2u
#define KT_ELF_SHT_DYNSYM 11u
#define KT_ELF_DT_NULL 0
#define KT_ELF_DT_HASH 4
#define KT_ELF_DT_STRTAB 5
#define KT_ELF_DT_SYMTAB 6
#define KT_ELF_DT_RELA 7
#define KT_ELF_DT_RELASZ 8
#define KT_ELF_DT_RELAENT 9
#define KT_ELF_DT_STRSZ 10
#define KT_ELF_DT_SYMENT 11
#define KT_ELF_DT_INIT 12
#define KT_ELF_DT_INIT_ARRAY 25
#define KT_ELF_DT_INIT_ARRAYSZ 27
#define KT_ELF_DT_GNU_HASH 0x6ffffef5
#define KT_ELF_R_AARCH64_RELATIVE 1027u

struct kt_elf64_ehdr {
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

struct kt_elf64_phdr {
	uint32_t p_type;
	uint32_t p_flags;
	uint64_t p_offset;
	uint64_t p_vaddr;
	uint64_t p_paddr;
	uint64_t p_filesz;
	uint64_t p_memsz;
	uint64_t p_align;
};

struct kt_elf64_shdr {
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

struct kt_elf64_sym {
	uint32_t st_name;
	uint8_t st_info;
	uint8_t st_other;
	uint16_t st_shndx;
	uint64_t st_value;
	uint64_t st_size;
};

struct kt_elf64_dyn {
	int64_t d_tag;
	uint64_t d_val;
};

struct kt_elf64_rela {
	uint64_t r_offset;
	uint64_t r_info;
	int64_t r_addend;
};

struct kt_elf_info {
	char backing_path[512];
	char match_name[KTRACE_MAX_MATCH_NAME];
	uint64_t file_base_off;
	uint64_t trigger_file_off;
	uint64_t trigger_seg_vaddr;
	uint32_t range_count;
	struct ktrace_va_range rel_ranges[KTRACE_MAX_RANGES];
};

int kt_valid_pkg_name(const char *pkg);
int kt_resolve_pkg_uid(const char *pkg, uint32_t *uid_out);
int kt_resolve_pkg_so(const char *pkg, const char *so_name,
	uint64_t page_size, struct kt_elf_info *out);
int kt_resolve_file_so(const char *path, const char *so_name,
	uint64_t page_size, struct kt_elf_info *out);
int kt_resolve_elf_entry(const struct kt_elf_info *info,
	const char *entry_spec, uint64_t *vaddr_out);
int kt_launch_pkg(const char *pkg);
int kt_force_stop_pkg(const char *pkg);

#endif

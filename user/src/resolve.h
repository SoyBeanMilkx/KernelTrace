#ifndef KTRACE_USER_RESOLVE_H
#define KTRACE_USER_RESOLVE_H

#include <abi.h>
#include <stdint.h>

#define KT_ELF_PT_LOAD 1u
#define KT_ELF_PF_X 1u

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

struct kt_elf_info {
	char match_name[KTRACE_MAX_MATCH_NAME];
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
int kt_launch_pkg(const char *pkg);
int kt_force_stop_pkg(const char *pkg);

#endif

#ifndef KTRACE_USER_RESOLVE_H
#define KTRACE_USER_RESOLVE_H

#include <abi.h>
#include <stdint.h>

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

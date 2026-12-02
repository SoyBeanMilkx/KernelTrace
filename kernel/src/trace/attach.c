#include "attach.h"

#include <asm/current.h>
#include <kputils.h>
#include <linux/string.h>

#include "kapi/kapi.h"
#include "session.h"

int attach_resolve(const struct ktrace_config_req *cfg, const struct kt_mapping *mapping,
	struct kt_trace_target *target) {
	char name[KTRACE_MAX_MATCH_NAME];
	uint64_t base;
	uint32_t i;
	int32_t tgid;

	if ((uint32_t)current_uid() != cfg->target_uid ||
	    !(mapping->prot & KT_PROT_EXEC) || mapping->fd < 0 || !mapping->length)
		return 0;
	if (!mapping->address || mapping->address >= (uint64_t)-4095LL)
		return 0;
	if ((cfg->cfg_flags & KTRACE_CFG_MATCH_FILE_OFF) &&
	    mapping->file_offset != cfg->match_file_off)
		return 0;
	if (kapi_fd_basename(mapping->fd, name, sizeof(name)) || strcmp(name, cfg->match_name))
		return 0;
	tgid = kapi_task_tgid(current);
	if (tgid <= 0)
		return 0;

	base = mapping->address - ((cfg->cfg_flags & KTRACE_CFG_MATCH_FILE_OFF) ?
		cfg->match_seg_vaddr : mapping->file_offset);
	target->pid = tgid;
	target->base = base;
	target->entry_pc = cfg->deferred_entry_off ? base + cfg->deferred_entry_off : 0;
	target->range_count = cfg->range_count;
	for (i = 0; i < cfg->range_count; i++) {
		target->ranges[i].start = base + cfg->ranges[i].start;
		target->ranges[i].end = base + cfg->ranges[i].end;
	}
	if (!target->range_count) {
		target->range_count = 1;
		target->ranges[0].start = mapping->address;
		target->ranges[0].end = mapping->address + ((mapping->length + 4095ULL) & ~4095ULL);
	}
	return 1;
}

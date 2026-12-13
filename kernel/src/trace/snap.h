#ifndef KTRACE_SNAP_H
#define KTRACE_SNAP_H

#include <abi.h>

#define KT_SNAP_MAX_BYTES 256u
#define KT_SNAP_PEEK_BYTES 64u
#define KT_SNAP_RAW_BYTES 64u
#define KT_SNAP_DEFAULT_BULK_CAP 4096u
#define KT_SNAP_MAX_BULK_CAP 65536u
#define KT_SNAP_RING_RESERVE_SHIFT 2u
#define KT_SNAP_ACTIVE_RULES 4u
#define KT_SNAP_PAGE_SIZE 4096u
#define KT_SNAP_EXT_ARGS 6u
#define KT_SNAP_CACHE_SLOTS 16u
#define KT_SNAP_CACHE_TTL_STEPS 64ULL
#define KT_SNAP_REG_NATIVES_SLOT 215u
#define KT_SNAP_REG_NATIVES_MAX 16u

#define KT_NR_GETCWD 17u
#define KT_NR_MKDIRAT 34u
#define KT_NR_UNLINKAT 35u
#define KT_NR_RENAMEAT 38u
#define KT_NR_STATFS 43u
#define KT_NR_FACCESSAT 48u
#define KT_NR_CHDIR 49u
#define KT_NR_FCHMODAT 53u
#define KT_NR_OPENAT 56u
#define KT_NR_READ 63u
#define KT_NR_WRITE 64u
#define KT_NR_PREAD64 67u
#define KT_NR_PWRITE64 68u
#define KT_NR_READLINKAT 78u
#define KT_NR_NEWFSTATAT 79u
#define KT_NR_UNAME 160u
#define KT_NR_PRCTL 167u
#define KT_NR_BIND 200u
#define KT_NR_CONNECT 203u
#define KT_NR_SENDTO 206u
#define KT_NR_RECVFROM 207u
#define KT_NR_EXECVE 221u
#define KT_SNAP_NR_MMAP 222u
#define KT_NR_RENAMEAT2 276u
#define KT_NR_GETRANDOM 278u
#define KT_NR_OPENAT2 437u
#define KT_NR_FACCESSAT2 439u

#define KT_PR_SET_NAME 15ULL
#define KT_PR_GET_NAME 16ULL
#define KT_MAP_ANONYMOUS 0x20u
#define KT_U64_MAX (~0ULL)

struct pt_regs;
struct kt_mapping;

struct kt_snap_cache_entry {
	uint64_t va;
	uint64_t last_step;
	uint32_t hash;
	uint16_t len;
	uint16_t valid;
};

struct kt_snap_pending_rule {
	uint64_t ptr_va;
	uint64_t len_val;
	uint64_t mul_val;
	uint32_t max_bytes;
	uint32_t flags;
};

struct kt_snap_state {
	uint32_t svc_nr;
	uint32_t ext_arg_count;
	uint64_t svc_len;
	uint64_t svc_buf_va;
	uint64_t cur_step;
	uint64_t ext_args[KT_SNAP_EXT_ARGS];
	uint32_t ext_hashes[KT_SNAP_EXT_ARGS];
	uint32_t pending_rule_count;
	struct kt_snap_pending_rule pending_rules[KT_SNAP_ACTIVE_RULES];
	uint32_t cache_cursor;
	struct kt_snap_cache_entry cache[KT_SNAP_CACHE_SLOTS];
};

void snap_reset(struct kt_snap_state *state);
void snap_prefault_mmap(const struct kt_mapping *mapping,
	const struct ktrace_config_req *cfg);
void snap_svc_enter(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t step_count, const struct pt_regs *regs,
	const struct ktrace_config_req *cfg);
void snap_svc_exit(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t step_count, const struct pt_regs *regs,
	const struct ktrace_config_req *cfg);
void snap_ext_enter(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t step_count, uint64_t target_pc,
	const struct pt_regs *regs, const struct ktrace_config_req *cfg);
void snap_ext_exit(struct kt_snap_state *state, uint32_t tid,
	uint32_t invocation_id, uint64_t step_count, const struct pt_regs *regs,
	const struct ktrace_config_req *cfg);

#endif

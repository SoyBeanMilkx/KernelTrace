#ifndef KTRACE_ABI_H
#define KTRACE_ABI_H

#ifdef __KERNEL__
#include <ktypes.h>
#else
#include <stdint.h>
#endif

#define KTRACE_MAGIC 0x4B545243u
#define KTRACE_ABI_MAJOR 2u
#define KTRACE_ABI_MINOR 3u
#define KTRACE_PRCTL_RPC 0x54524301u

#define KTRACE_MAX_RANGES 16u
#define KTRACE_MAX_THREADS 64u
#define KTRACE_MAX_MATCH_NAME 64u
#define KTRACE_MAX_SNAP_RULES 64u

#define KTRACE_REG_BIT_SP     (1ULL << 31)
#define KTRACE_REG_BIT_PSTATE (1ULL << 32)
#define KTRACE_REG_COUNT      33u

enum ktrace_op {
	KTRACE_OP_PING = 1,
	KTRACE_OP_CONFIGURE = 2,
	KTRACE_OP_START = 3,
	KTRACE_OP_STOP = 4,
	KTRACE_OP_DRAIN = 5,
	KTRACE_OP_STATUS = 6,
	KTRACE_OP_PREPARE_UNLOAD = 7,
};

enum ktrace_record_flags {
	KTRACE_REC_FULL_REGS = 1u << 0,
	KTRACE_REC_ATOMIC_SKIP = 1u << 1,
	KTRACE_REC_EXT_RETURN = 1u << 2,
	KTRACE_REC_LOOP_BREAK = 1u << 3,
	KTRACE_REC_CALL_RETURN = 1u << 4,
	KTRACE_REC_FUNC_RETURN = 1u << 5,
	KTRACE_REC_MEM_SNAP = 1u << 6,
};

struct ktrace_va_range {
	uint64_t start;
	uint64_t end;
};

struct ktrace_req_hdr {
	uint32_t magic;
	uint16_t abi_major;
	uint16_t abi_minor;
	uint16_t op;
	uint16_t flags;
	uint32_t struct_size;
};

struct ktrace_rsp_hdr {
	uint32_t magic;
	uint16_t abi_major;
	uint16_t abi_minor;
	int32_t status;
	uint32_t struct_size;
};

enum ktrace_cfg_flags {
	KTRACE_CFG_DEFERRED_MMAP = 1u << 0,
	KTRACE_CFG_MATCH_FILE_OFF = 1u << 1,
	KTRACE_CFG_ONCE = 1u << 2,
	KTRACE_CFG_NO_FOLLOW = 1u << 3,
	KTRACE_CFG_MODULE_MODE = 1u << 4,
	KTRACE_CFG_NO_SNAP = 1u << 5,
	KTRACE_CFG_SNAP_RAW = 1u << 6,
	KTRACE_CFG_NO_LOSSLESS = 1u << 7,
};

enum ktrace_snap_when {
	KTRACE_SNAP_ENTER = 1u << 0,
	KTRACE_SNAP_EXIT = 1u << 1,
};

enum ktrace_snap_rule_flags {
	KTRACE_SNAP_LEN_RET = 1u << 0,
	KTRACE_SNAP_LEN_MUL = 1u << 1,
	KTRACE_SNAP_LEN_DEREF32 = 1u << 2,
	KTRACE_SNAP_LEN_DEREF64 = 1u << 3,
	KTRACE_SNAP_PTR_RET = 1u << 4,
	KTRACE_SNAP_HEAD_TAIL = 1u << 5,
	KTRACE_SNAP_NONZERO_FD = 1u << 6,
};

struct ktrace_snap_rule {
	uint64_t target_va;
	uint32_t max_bytes;
	uint8_t when;
	uint8_t ptr_reg;
	uint8_t len_reg;
	uint8_t mul_reg;
	uint32_t flags;
	uint32_t reserved;
};

struct ktrace_config_req {
	struct ktrace_req_hdr hdr;
	int32_t target_pid;
	uint32_t range_count;
	uint64_t entry_pc;
	uint64_t max_steps;
	uint32_t loop_limit;
	uint32_t cfg_flags;
	uint32_t target_uid;
	uint32_t snap_rule_count;
	uint64_t match_file_off;
	uint64_t match_seg_vaddr;
	uint64_t deferred_entry_off;
	char match_name[KTRACE_MAX_MATCH_NAME];
	struct ktrace_va_range ranges[KTRACE_MAX_RANGES];
	uint32_t snap_cap;
	uint32_t snap_reserved;
	struct ktrace_snap_rule snap_rules[KTRACE_MAX_SNAP_RULES];
};

struct ktrace_drain_req {
	struct ktrace_req_hdr hdr;
	uint64_t user_buf;
	uint32_t user_buf_size;
	uint32_t reserved;
};

struct ktrace_drain_rsp {
	struct ktrace_rsp_hdr hdr;
	uint32_t bytes_written;
	uint32_t records_dropped;
};

enum ktrace_stop_reason {
	KTRACE_STOP_UNKNOWN = 0,
	KTRACE_STOP_REQUEST,
	KTRACE_STOP_RETURN,
	KTRACE_STOP_LIMIT,
	KTRACE_STOP_LOOP,
	KTRACE_STOP_RANGE,
	KTRACE_STOP_ERROR,
};

struct ktrace_status_rsp {
	struct ktrace_rsp_hdr hdr;
	uint32_t running;
	uint32_t active_threads;
	uint64_t total_steps;
	uint64_t dropped_records;
	uint64_t atomic_skips;
	uint64_t ext_skips;
	uint32_t kernel_version;
	uint32_t btf_ready;
	int32_t resolved_pid;
	uint32_t waiting_mmap;
	uint64_t resolved_base;
	uint64_t resolved_entry_pc;
	uint64_t dropped_snap;
	uint64_t produced_bytes;
	uint64_t slot_failures;
	uint64_t record_errors;
	uint64_t loop_breaks;
	uint32_t stop_reason;
	uint32_t reserved;
};

#define KTRACE_STATUS_BASE_SIZE __builtin_offsetof(struct ktrace_status_rsp, produced_bytes)

_Static_assert(KTRACE_STATUS_BASE_SIZE == 96, "status ABI prefix");

struct ktrace_record_hdr {
	uint64_t timestamp;
	uint64_t pc;
	uint64_t reg_mask;
	uint32_t tid;
	uint32_t insn;
	uint16_t cpu;
	uint16_t flags;
	uint32_t invocation_id;
};

#endif

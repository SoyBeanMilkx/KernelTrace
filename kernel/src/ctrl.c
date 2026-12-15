#include "ctrl.h"

#include <abi.h>
#include <kputils.h>
#include <linux/errno.h>
#include <linux/string.h>
#include <log.h>
#include <syscall.h>

#include "kapi/kapi.h"
#include "ring.h"
#include "trace/tracer.h"

static uint64_t g_rpc_active;
static uint32_t g_rpc_accepting;
static int g_prctl_hooked;
static int g_prctl_is_fp;

static int rpc_gate_enter(void) {
	__atomic_add_fetch(&g_rpc_active, 1, __ATOMIC_ACQ_REL);
	return __atomic_load_n(&g_rpc_accepting, __ATOMIC_ACQUIRE) != 0;
}

static void rpc_gate_leave(void) {
	__atomic_sub_fetch(&g_rpc_active, 1, __ATOMIC_RELEASE);
}

static void init_rsp_hdr(struct ktrace_rsp_hdr *rsp, uint32_t size, int32_t status) {
	rsp->magic = KTRACE_MAGIC;
	rsp->abi_major = KTRACE_ABI_MAJOR;
	rsp->abi_minor = KTRACE_ABI_MINOR;
	rsp->status = status;
	rsp->struct_size = size;
}

static uint32_t expected_req_size(uint16_t op) {
	switch (op) {
	case KTRACE_OP_PING:
	case KTRACE_OP_START:
	case KTRACE_OP_STOP:
	case KTRACE_OP_STATUS:
	case KTRACE_OP_PREPARE_UNLOAD:
	case KTRACE_OP_DRAIN_STOP:
		return sizeof(struct ktrace_req_hdr);
	case KTRACE_OP_CONFIGURE:
		return sizeof(struct ktrace_config_req);
	case KTRACE_OP_DRAIN:
		return sizeof(struct ktrace_drain_req);
	default:
		return 0;
	}
}

static uint32_t expected_rsp_size(uint16_t op) {
	switch (op) {
	case KTRACE_OP_PING:
	case KTRACE_OP_CONFIGURE:
	case KTRACE_OP_START:
	case KTRACE_OP_STOP:
	case KTRACE_OP_PREPARE_UNLOAD:
	case KTRACE_OP_DRAIN_STOP:
		return sizeof(struct ktrace_rsp_hdr);
	case KTRACE_OP_DRAIN:
		return sizeof(struct ktrace_drain_rsp);
	case KTRACE_OP_STATUS:
		return sizeof(struct ktrace_status_rsp);
	default:
		return 0;
	}
}

static int dispatch_rpc(const struct ktrace_req_hdr *req, struct ktrace_rsp_hdr *rsp) {
	switch (req->op) {
	case KTRACE_OP_PING:
		return 0;
	case KTRACE_OP_CONFIGURE:
		return tracer_configure((const struct ktrace_config_req *)req);
	case KTRACE_OP_START:
		return tracer_start();
	case KTRACE_OP_STOP:
		return tracer_stop();
	case KTRACE_OP_DRAIN: {
		const struct ktrace_drain_req *dreq = (const struct ktrace_drain_req *)req;
		struct ktrace_drain_rsp *drsp = (struct ktrace_drain_rsp *)rsp;
		return ring_drain_to_user((void *)dreq->user_buf, dreq->user_buf_size,
			&drsp->bytes_written, &drsp->records_dropped);
	}
	case KTRACE_OP_STATUS:
		tracer_get_status((struct ktrace_status_rsp *)rsp);
		return 0;
	case KTRACE_OP_PREPARE_UNLOAD:
		tracer_prepare_unload();
		return 0;
	case KTRACE_OP_DRAIN_STOP:
		return tracer_drain_stop();
	default:
		return -ENOSYS;
	}
}

static long handle_rpc(unsigned long req_addr, unsigned long req_size,
	unsigned long rsp_addr, unsigned long rsp_size) {
	union kt_rpc_req req_buf;
	union kt_rpc_rsp rsp_buf;
	struct ktrace_req_hdr *req = &req_buf.hdr;
	struct ktrace_rsp_hdr *rsp = &rsp_buf.hdr;
	uint32_t need_req;
	uint32_t need_rsp;
	int status;
	int copied;
	long rc;

	if (current_uid() != 0)
		return -EPERM;

	if (!req_addr || !rsp_addr ||
	    req_size < sizeof(struct ktrace_req_hdr) || req_size > sizeof(req_buf) ||
	    rsp_size < sizeof(struct ktrace_rsp_hdr) || rsp_size > KT_RPC_MAX_RSP)
		return -EINVAL;

	rc = kapi_copy_from_user_bytes(&req_buf, (const void *)req_addr, (size_t)req_size);
	if (rc)
		return rc;

	if (req->magic != KTRACE_MAGIC ||
	    req->abi_major != KTRACE_ABI_MAJOR ||
	    req->abi_minor > KTRACE_ABI_MINOR ||
	    (ktrace_record_op(req->op) && req->abi_minor != KTRACE_ABI_MINOR) ||
	    req->flags != 0 ||
	    req->struct_size != req_size)
		return -EINVAL;

	need_req = expected_req_size(req->op);
	need_rsp = expected_rsp_size(req->op);
	if (!need_req || !need_rsp || req_size != need_req || need_rsp > sizeof(rsp_buf))
		return -EINVAL;

	memset(&rsp_buf, 0, need_rsp);
	if (req->op == KTRACE_OP_STATUS && rsp_size < need_rsp)
		need_rsp = rsp_size >= KTRACE_STATUS_V4_SIZE ?
			KTRACE_STATUS_V4_SIZE : KTRACE_STATUS_BASE_SIZE;
	if (rsp_size < need_rsp) {
		init_rsp_hdr(rsp, sizeof(*rsp), -ENOSPC);
		need_rsp = sizeof(*rsp);
	} else {
		status = dispatch_rpc(req, rsp);
		init_rsp_hdr(rsp, need_rsp, status);
	}

	copied = kapi_copy_to_user_bytes((void *)rsp_addr, &rsp_buf, (int)need_rsp);
	return copied == (int)need_rsp ? 0 : -EFAULT;
}

static void prctl_before(hook_fargs5_t *args, void *udata) {
	int accepted;

	(void)udata;
	if (args->skip_origin || syscall_argn(args, 0) != KTRACE_PRCTL_RPC)
		return;

	accepted = rpc_gate_enter();
	args->skip_origin = 1;
	if (!accepted) {
		args->ret = -ESHUTDOWN;
	} else {
		args->ret = handle_rpc(syscall_argn(args, 1), syscall_argn(args, 2),
			syscall_argn(args, 3), syscall_argn(args, 4));
	}
	rpc_gate_leave();
}

int control_init(void) {
	hook_err_t err;

	__atomic_store_n(&g_rpc_active, 0, __ATOMIC_RELAXED);
	__atomic_store_n(&g_rpc_accepting, 0u, __ATOMIC_RELEASE);
	g_prctl_hooked = 0;
	g_prctl_is_fp = 0;

	err = fp_hook_syscalln(KT_NR_PRCTL, 5, prctl_before, 0, 0);
	if (!err) {
		g_prctl_is_fp = 1;
	} else {
		err = inline_hook_syscalln(KT_NR_PRCTL, 5, prctl_before, 0, 0);
		if (err) {
			loge("hook prctl syscall failed: %d\n", err);
			return (int)err;
		}
	}
	g_prctl_hooked = 1;
	return 0;
}

void control_start(void) {
	__atomic_store_n(&g_rpc_accepting, 1u, __ATOMIC_RELEASE);
}

void control_exit(void) {
	__atomic_store_n(&g_rpc_accepting, 0u, __ATOMIC_RELEASE);
	if (g_prctl_hooked) {
		if (g_prctl_is_fp) {
			fp_unhook_syscalln(KT_NR_PRCTL, prctl_before, 0);
		} else {
			uintptr_t addr = syscalln_name_addr(KT_NR_PRCTL, 0);
			if (addr)
				hook_unwrap_remove((void *)addr, prctl_before, 0, 0);
		}
		g_prctl_hooked = 0;
		g_prctl_is_fp = 0;
	}
	kapi_sync_rcu();
	while (__atomic_load_n(&g_rpc_active, __ATOMIC_ACQUIRE))
		__atomic_signal_fence(__ATOMIC_ACQUIRE);
}

static void write_ctl_msg(char *__user out_msg, int outlen, const char *msg) {
	int len;

	if (!out_msg || outlen <= 1 || !msg)
		return;
	len = (int)strlen(msg);
	if (len >= outlen)
		len = outlen - 1;
	(void)kapi_copy_to_user_bytes(out_msg, msg, len);
	(void)kapi_copy_to_user_bytes(out_msg + len, "", 1);
}

long control_ctl0(const char *ctl_args, char *__user out_msg, int outlen) {
	if (!__atomic_load_n(&g_rpc_accepting, __ATOMIC_ACQUIRE))
		return -ENODEV;

	if (!ctl_args || strcmp(ctl_args, "ping") == 0) {
		write_ctl_msg(out_msg, outlen, "ktrace: pong\n");
		return 0;
	}
	if (strcmp(ctl_args, "stop") == 0) {
		tracer_stop();
		write_ctl_msg(out_msg, outlen, "ktrace: stopped\n");
		return 0;
	}
	if (strcmp(ctl_args, "drain-stop") == 0) {
		tracer_drain_stop();
		write_ctl_msg(out_msg, outlen, "ktrace: draining\n");
		return 0;
	}
	if (strcmp(ctl_args, "unload") == 0) {
		tracer_prepare_unload();
		write_ctl_msg(out_msg, outlen, "ktrace: prepared for unload\n");
		return 0;
	}
	write_ctl_msg(out_msg, outlen, "ktrace: unknown cmd (ping|stop|drain-stop|unload)\n");
	return -EINVAL;
}

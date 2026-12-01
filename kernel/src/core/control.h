#ifndef KTRACE_CORE_CONTROL_H
#define KTRACE_CORE_CONTROL_H

#include <abi.h>
#include <ktypes.h>

#define KT_NR_PRCTL 167
#define KT_RPC_MAX_RSP 4096u

union kt_rpc_req {
	struct ktrace_req_hdr hdr;
	struct ktrace_config_req config;
	struct ktrace_drain_req drain;
};

union kt_rpc_rsp {
	struct ktrace_rsp_hdr hdr;
	struct ktrace_drain_rsp drain;
	struct ktrace_status_rsp status;
};

int control_init(void);
void control_start(void);
void control_exit(void);

long control_ctl0(const char *ctl_args, char *__user out_msg, int outlen);

#endif

#ifndef KTRACE_CORE_CONTROL_H
#define KTRACE_CORE_CONTROL_H

#include <ktypes.h>

#define KT_NR_PRCTL 167
#define KT_RPC_MAX_REQ 4096u
#define KT_RPC_MAX_RSP 4096u

int control_init(void);
void control_start(void);
void control_exit(void);

long control_ctl0(const char *ctl_args, char *__user out_msg, int outlen);

#endif

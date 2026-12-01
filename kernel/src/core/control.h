#ifndef KTRACE_CORE_CONTROL_H
#define KTRACE_CORE_CONTROL_H

#include <ktypes.h>

int control_init(void);
void control_start(void);
void control_exit(void);

long control_ctl0(const char *ctl_args, char *__user out_msg, int outlen);

#endif

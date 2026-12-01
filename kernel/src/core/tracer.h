#ifndef KTRACE_CORE_TRACER_H
#define KTRACE_CORE_TRACER_H

#include <abi.h>
#include <ktypes.h>

int tracer_init(void);
void tracer_exit(void);

int tracer_configure(const struct ktrace_config_req *cfg);
int tracer_start(void);
int tracer_stop(void);
void tracer_prepare_unload(void);
void tracer_get_status(struct ktrace_status_rsp *out);

#endif

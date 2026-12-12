#ifndef KTRACE_USER_SESSION_H
#define KTRACE_USER_SESSION_H

#include "affinity.h"
#include "options.h"
#include "output.h"

struct kt_session {
	struct ktrace_config_req cfg;
	struct kt_trace_file_header header;
	struct kt_output output;
	struct kt_maps_buf maps;
	struct kt_maps_async maps_bg;
	struct kt_affinity affinity;
	uint64_t target_mask;
	uint64_t received;
	uint64_t dropped;
	uint64_t max_gap_ms;
	uint32_t flags;
	int failed;
};

int kt_prepare(struct kt_session *session, const struct kt_options *options);
void kt_attached(struct kt_session *s, const struct ktrace_status_rsp *st, int final);
int kt_run(const struct kt_options *options);
int kt_finish(struct kt_session *session, const struct kt_options *options);
void kt_print_status(const struct ktrace_status_rsp *status);

#endif

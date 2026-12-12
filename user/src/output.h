#ifndef KTRACE_OUTPUT_H
#define KTRACE_OUTPUT_H

#include "trailer.h"

#define KT_CHUNK_MB 4u
#define KT_CHUNK_BYTES (KT_CHUNK_MB * 1024u * 1024u)

struct kt_output {
	const char *path;
	char *temporary;
	struct kt_async_writer writer;
};

int kt_output_open(struct kt_output *out, const char *path,
	const struct kt_trace_file_header *header, uint32_t buf_mb);
void kt_output_abort(struct kt_output *out);
int kt_output_finish(struct kt_output *out, struct kt_trace_file_header *header,
	struct kt_trailer_meta *meta, const struct kt_maps_buf *maps, int include_syms,
	uint64_t received, struct kt_trailer_stats *stats);

#endif

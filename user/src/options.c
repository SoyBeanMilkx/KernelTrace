#include "options.h"
#include "io.h"
#include "resolve.h"

#include <ctype.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

void kt_print_usage(const char *prog) {
	fprintf(stderr,
		"Usage:\n"
		"  %s ping\n"
		"  %s status\n"
		"  %s stop\n"
		"  %s unload-prep\n"
		"  %s sym-init\n"
		"  %s trace <pid> <so_name> [--entry <hex_off>] [--entry-va <hex_va>]\n"
		"        [--no-follow] [--module] [--range <start_hex>-<end_hex>] [--once]\n"
		"        [--no-snap] [--snap-raw] [--no-syms] [--pin-big] [--buf-mb <MB>]\n"
		"        [--max-steps <N>] [--loop-limit <N>] [--duration <sec>] [--out <file.ktr>]\n"
		"  %s trace --pkg <package> <so_name> [--entry <hex_off>] [--no-follow] [--module]\n"
		"        [--launch] [--once] [--no-snap] [--snap-raw] [--no-syms] [--pin-big]\n"
		"        [--so-path <path>] [--buf-mb <MB>] [--max-steps <N>] [--loop-limit <N>]\n"
		"        [--duration <sec>] [--out <file.ktr>]\n"
		"  %s trace --uid <uid> <so_name> [--so-path <path>] [--entry <hex_off>]\n"
		"        [--no-follow] [--module] [--once] [--no-snap] [--snap-raw] [--no-syms]\n"
		"        [--pin-big] [--buf-mb <MB>] [--max-steps <N>] [--loop-limit <N>]\n"
		"        [--duration <sec>] [--out <file.ktr>]\n",
		prog, prog, prog, prog, prog, prog, prog, prog);
}

static int number(const char *s, int base, uint64_t limit, uint64_t *out, char **end) {
	char *p;
	uint64_t value;

	if (!isxdigit((unsigned char)*s))
		return 0;
	errno = 0;
	value = strtoull(s, &p, base);
	if (errno || p == s || (!end && *p) || value > limit)
		return 0;
	if (end)
		*end = p;
	*out = value;
	return 1;
}

static int invalid(const char *option) {
	fprintf(stderr, "invalid or incompatible option: %s\n", option);
	return 1;
}

int kt_parse_options(int argc, char **argv, struct kt_options *o) {
	int i = 2;
	uint64_t value;

	*o = (struct kt_options){
		.buf_mb = 128,
		.loop_limit = 500000,
		.out_path = "trace.ktr",
		.include_syms = 1,
	};
	if (argc < 4) {
		kt_print_usage(argv[0]);
		return 1;
	}
	if (!strcmp(argv[i], "--pkg") || !strcmp(argv[i], "--uid")) {
		if (argc < 5)
			return invalid(argv[i]);
		o->flags |= KTRACE_CFG_DEFERRED_MMAP;
		if (!strcmp(argv[i++], "--pkg")) {
			o->pkg = argv[i++];
			if (!kt_valid_pkg_name(o->pkg))
				return invalid("--pkg");
		} else {
			if (!number(argv[i++], 10, UINT32_MAX, &value, NULL))
				return invalid("--uid");
			o->uid = (uint32_t)value;
		}
	} else {
		if (!number(argv[i++], 10, INT32_MAX, &value, NULL) || !value)
			return invalid("pid");
		o->pid = (int32_t)value;
	}
	o->so_name = argv[i++];
	if (!strncmp(o->so_name, "--", 2) || !*kt_path_basename(o->so_name))
		return invalid("so_name");

	while (i < argc) {
		const char *arg = argv[i++];

		if (!strcmp(arg, "--once"))
			o->flags |= KTRACE_CFG_ONCE;
		else if (!strcmp(arg, "--module"))
			o->flags |= KTRACE_CFG_MODULE_MODE;
		else if (!strcmp(arg, "--no-follow"))
			o->flags |= KTRACE_CFG_NO_FOLLOW;
		else if (!strcmp(arg, "--no-snap"))
			o->flags |= KTRACE_CFG_NO_SNAP;
		else if (!strcmp(arg, "--snap-raw"))
			o->flags |= KTRACE_CFG_SNAP_RAW;
		else if (!strcmp(arg, "--no-syms"))
			o->include_syms = 0;
		else if (!strcmp(arg, "--pin-big"))
			o->pin_big = 1;
		else if (!strcmp(arg, "--launch"))
			o->auto_launch = 1;
		else if (i >= argc || !argv[i][0] || !strncmp(argv[i], "--", 2))
			return invalid(arg);
		else if (!strcmp(arg, "--out"))
			o->out_path = argv[i++];
		else if (!strcmp(arg, "--so-path"))
			o->so_path = argv[i++];
		else if (!strcmp(arg, "--entry") || !strcmp(arg, "--entry-va")) {
			if (o->has_entry || !number(argv[i++], 16, UINT64_MAX, &o->entry, NULL))
				return invalid(arg);
			o->absolute = !strcmp(arg, "--entry-va");
			o->has_entry = 1;
		} else if (!strcmp(arg, "--range")) {
			char *sep;
			struct ktrace_va_range range;

			if (o->extra_count == KTRACE_MAX_RANGES ||
			    !number(argv[i++], 16, UINT64_MAX, &range.start, &sep) || *sep != '-' ||
			    !number(sep + 1, 16, UINT64_MAX, &range.end, NULL) || range.end <= range.start)
				return invalid(arg);
			o->extra_ranges[o->extra_count++] = range;
		} else if (!strcmp(arg, "--max-steps")) {
			if (!number(argv[i++], 10, UINT64_MAX, &o->max_steps, NULL))
				return invalid(arg);
		} else {
			if (!number(argv[i++], 10, UINT32_MAX, &value, NULL))
				return invalid(arg);
			if (!strcmp(arg, "--buf-mb")) {
				if (value < 8 || value > 512)
					return invalid(arg);
				o->buf_mb = (uint32_t)value;
			} else if (!strcmp(arg, "--loop-limit")) {
				o->loop_limit = (uint32_t)value;
			} else if (!strcmp(arg, "--duration")) {
				o->duration_ms = value * 1000;
			} else {
				return invalid(arg);
			}
		}
	}
	if (o->auto_launch && !o->pkg)
		return invalid("--launch");
	if (o->so_path && o->pid)
		return invalid("--so-path");
	if (!o->pid && !o->pkg && !o->so_path &&
	    strlen(kt_path_basename(o->so_name)) >= KTRACE_MAX_MATCH_NAME)
		return invalid("so_name");
	if (o->extra_count && !o->pid)
		return invalid("--range");
	if (o->absolute && (!o->pid || !o->entry))
		return invalid("--entry-va");
	if (!o->pid && o->has_entry && !o->entry)
		return invalid("--entry");
	if ((o->flags & KTRACE_CFG_NO_FOLLOW) && (!o->has_entry || (o->flags & KTRACE_CFG_MODULE_MODE)))
		return invalid("--no-follow");
	if ((o->flags & KTRACE_CFG_NO_SNAP) && (o->flags & KTRACE_CFG_SNAP_RAW))
		return invalid("--snap-raw");
	return 0;
}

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
		"  %s drain-stop\n"
		"  %s unload-prep\n"
		"  %s sym-init\n"
		"  %s trace <pid> <so_name> [--entry <hex_off>] [--entry-va <hex_va>]\n"
		"        [--no-follow] [--module] [--range <start_hex>-<end_hex>] [--once|--count <N>]\n"
		"        [--no-snap] [--snap-raw] [--snap-cap <bytes>]\n"
		"        [--snap-fn <lib!sym:enter|exit|both:ptr:len[:max]>]\n"
		"        [--no-syms] [--no-lossless] [--pin-big] [--buf-mb <MB>]\n"
		"        [--max-steps <N>] [--loop-limit <N>] [--duration <sec>] [--out <file.ktr>]\n"
		"  %s trace --pkg <package> <so_name> [--entry <hex_off>] [--no-follow] [--module]\n"
		"        [--launch] [--once|--count <N>] [--no-snap] [--snap-raw] [--snap-cap <bytes>]\n"
		"        [--snap-fn <spec>] [--no-syms] [--no-lossless] [--pin-big]\n"
		"        [--so-path <path>] [--buf-mb <MB>] [--max-steps <N>]\n"
		"        [--loop-limit <N>] [--duration <sec>] [--out <file.ktr>]\n"
		"  %s trace --uid <uid> <so_name> [--so-path <path>] [--entry <hex_off>]\n"
		"        [--no-follow] [--module] [--once|--count <N>] [--no-snap] [--snap-raw]\n"
		"        [--snap-cap <bytes>] [--snap-fn <spec>] [--no-syms] [--no-lossless]\n"
		"        [--pin-big] [--buf-mb <MB>] [--max-steps <N>] [--loop-limit <N>]\n"
		"        [--duration <sec>] [--out <file.ktr>]\n",
		prog, prog, prog, prog, prog, prog, prog, prog, prog);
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

static int parse_reg_arg(const char *s, uint8_t *out) {
	if (!s || (s[0] != 'x' && s[0] != 'X') || s[1] < '0' || s[1] > '7' || s[2] != '\0')
		return 0;
	*out = (uint8_t)(s[1] - '0');
	return 1;
}

static int parse_snap_len(const char *s, struct kt_snap_spec *spec) {
	const char *star;

	if (!s || !s[0])
		return 0;
	if (!strcmp(s, "ret")) {
		spec->flags |= KTRACE_SNAP_LEN_RET;
		return 1;
	}
	if (!strncmp(s, "ret*", 4)) {
		if (!parse_reg_arg(s + 4, &spec->mul_reg))
			return 0;
		spec->flags |= KTRACE_SNAP_LEN_RET | KTRACE_SNAP_LEN_MUL;
		return 1;
	}
	if (!strncmp(s, "*64", 3)) {
		if (!parse_reg_arg(s + 3, &spec->len_reg))
			return 0;
		spec->flags |= KTRACE_SNAP_LEN_DEREF64;
		return 1;
	}
	if (s[0] == '*') {
		if (!parse_reg_arg(s + 1, &spec->len_reg))
			return 0;
		spec->flags |= KTRACE_SNAP_LEN_DEREF32;
		return 1;
	}
	star = strchr(s, '*');
	if (star) {
		char lhs[8];
		size_t n = (size_t)(star - s);
		if (n == 0 || n >= sizeof(lhs))
			return 0;
		memcpy(lhs, s, n);
		lhs[n] = '\0';
		if (!parse_reg_arg(lhs, &spec->len_reg) || !parse_reg_arg(star + 1, &spec->mul_reg))
			return 0;
		spec->flags |= KTRACE_SNAP_LEN_MUL;
		return 1;
	}
	return parse_reg_arg(s, &spec->len_reg);
}

static int parse_snap_spec(const char *arg, struct kt_snap_spec *spec) {
	char buf[256];
	char *bang;
	char *c1;
	char *c2;
	char *c3;
	char *c4;
	uint64_t cap = 0;

	if (!arg || strlen(arg) >= sizeof(buf))
		return 0;
	memset(spec, 0, sizeof(*spec));
	strcpy(buf, arg);
	bang = strchr(buf, '!');
	if (!bang || bang == buf)
		return 0;
	*bang = '\0';
	c1 = strchr(bang + 1, ':');
	if (!c1 || c1 == bang + 1)
		return 0;
	*c1 = '\0';
	c2 = strchr(c1 + 1, ':');
	if (!c2 || c2 == c1 + 1)
		return 0;
	*c2 = '\0';
	c3 = strchr(c2 + 1, ':');
	if (!c3 || c3 == c2 + 1)
		return 0;
	*c3 = '\0';
	c4 = strchr(c3 + 1, ':');
	if (c4)
		*c4 = '\0';

	if (strlen(buf) >= sizeof(spec->lib_name) || strlen(bang + 1) >= sizeof(spec->sym_name))
		return 0;
	strcpy(spec->lib_name, buf);
	strcpy(spec->sym_name, bang + 1);

	if (!strcmp(c1 + 1, "enter"))
		spec->when = KTRACE_SNAP_ENTER;
	else if (!strcmp(c1 + 1, "exit"))
		spec->when = KTRACE_SNAP_EXIT;
	else if (!strcmp(c1 + 1, "both"))
		spec->when = KTRACE_SNAP_ENTER | KTRACE_SNAP_EXIT;
	else
		return 0;

	spec->flags = KTRACE_SNAP_HEAD_TAIL;
	if (!strcmp(c2 + 1, "ret")) {
		spec->flags |= KTRACE_SNAP_PTR_RET;
		if (spec->when == KTRACE_SNAP_ENTER)
			return 0;
	} else if (!parse_reg_arg(c2 + 1, &spec->ptr_reg)) {
		return 0;
	}

	if (!parse_snap_len(c3 + 1, spec))
		return 0;

	if (c4) {
		if (!number(c4 + 1, 10, KT_SNAP_CAP_MAX, &cap, NULL) || cap < KT_SNAP_CAP_MIN)
			return 0;
		spec->max_bytes = (uint32_t)cap;
	}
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
		else if (!strcmp(arg, "--no-lossless"))
			o->flags |= KTRACE_CFG_NO_LOSSLESS;
		else if (!strcmp(arg, "--pin-big"))
			o->pin_big = 1;
		else if (!strcmp(arg, "--launch"))
			o->auto_launch = 1;
		else if (i >= argc || !argv[i][0] || !strncmp(argv[i], "--", 2))
			return invalid(arg);
		else if (!strcmp(arg, "--out"))
			o->out_path = argv[i++];
		else if (!strcmp(arg, "--snap-cap")) {
			if (!number(argv[i++], 10, KT_SNAP_CAP_MAX, &value, NULL) || value < KT_SNAP_CAP_MIN)
				return invalid("--snap-cap");
			o->snap_cap = (uint32_t)value;
		} else if (!strcmp(arg, "--snap-fn")) {
			if (o->snap_spec_count >= KT_MAX_CUSTOM_SNAPS ||
			    !parse_snap_spec(argv[i++], &o->snap_specs[o->snap_spec_count]))
				return invalid("--snap-fn");
			o->snap_spec_count++;
		} else if (!strcmp(arg, "--so-path"))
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
			} else if (!strcmp(arg, "--count")) {
				if (!value || o->max_calls)
					return invalid(arg);
				o->max_calls = (uint32_t)value;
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
	if (o->max_calls && ((o->flags & KTRACE_CFG_ONCE) || !o->has_entry ||
	    (o->flags & KTRACE_CFG_MODULE_MODE)))
		return invalid("--count");
	if ((o->flags & KTRACE_CFG_NO_SNAP) &&
	    ((o->flags & KTRACE_CFG_SNAP_RAW) || o->snap_cap || o->snap_spec_count))
		return invalid("--no-snap");
	return 0;
}

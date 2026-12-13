#include "snaprules.h"
#include "trailer.h"

#include <dirent.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

static const struct kt_snap_builtin g_builtin_snaps[] = {
	{"libc.so", "memcpy", KTRACE_SNAP_EXIT, 0, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "__memcpy_chk", KTRACE_SNAP_EXIT, 0, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "__memcpy_aarch64_simd", KTRACE_SNAP_EXIT, 0, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "__memcpy_aarch64", KTRACE_SNAP_EXIT, 0, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "__memcpy_aarch64_nt", KTRACE_SNAP_EXIT, 0, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "__memcpy_aarch64_mops", KTRACE_SNAP_EXIT, 0, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "memmove", KTRACE_SNAP_EXIT, 0, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "__memmove_chk", KTRACE_SNAP_EXIT, 0, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "__memmove_aarch64_simd", KTRACE_SNAP_EXIT, 0, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "__memmove_aarch64", KTRACE_SNAP_EXIT, 0, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "__memmove_aarch64_nt", KTRACE_SNAP_EXIT, 0, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "__memmove_aarch64_mops", KTRACE_SNAP_EXIT, 0, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "fread", KTRACE_SNAP_EXIT, 0, 0, 1,
		KTRACE_SNAP_LEN_RET | KTRACE_SNAP_LEN_MUL | KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "fread_unlocked", KTRACE_SNAP_EXIT, 0, 0, 1,
		KTRACE_SNAP_LEN_RET | KTRACE_SNAP_LEN_MUL | KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "fwrite", KTRACE_SNAP_ENTER, 0, 1, 2,
		KTRACE_SNAP_LEN_MUL | KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "read", KTRACE_SNAP_EXIT, 1, 0, 0,
		KTRACE_SNAP_LEN_RET | KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "pread", KTRACE_SNAP_EXIT, 1, 0, 0,
		KTRACE_SNAP_LEN_RET | KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "pread64", KTRACE_SNAP_EXIT, 1, 0, 0,
		KTRACE_SNAP_LEN_RET | KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "write", KTRACE_SNAP_ENTER, 1, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "pwrite", KTRACE_SNAP_ENTER, 1, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "pwrite64", KTRACE_SNAP_ENTER, 1, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "recv", KTRACE_SNAP_EXIT, 1, 0, 0,
		KTRACE_SNAP_LEN_RET | KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "recvfrom", KTRACE_SNAP_EXIT, 1, 0, 0,
		KTRACE_SNAP_LEN_RET | KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "send", KTRACE_SNAP_ENTER, 1, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "sendto", KTRACE_SNAP_ENTER, 1, 2, 0, KTRACE_SNAP_HEAD_TAIL},
	{"libc.so", "mmap", KTRACE_SNAP_EXIT, 0, 1, 0,
		KTRACE_SNAP_PTR_RET | KTRACE_SNAP_HEAD_TAIL | KTRACE_SNAP_NONZERO_FD},
	{"libc.so", "mmap64", KTRACE_SNAP_EXIT, 0, 1, 0,
		KTRACE_SNAP_PTR_RET | KTRACE_SNAP_HEAD_TAIL | KTRACE_SNAP_NONZERO_FD},
	{"libcrypto.so", "EVP_EncryptUpdate", KTRACE_SNAP_EXIT, 1, 2, 0,
		KTRACE_SNAP_LEN_DEREF32 | KTRACE_SNAP_HEAD_TAIL},
	{"libcrypto.so", "EVP_DecryptUpdate", KTRACE_SNAP_EXIT, 1, 2, 0,
		KTRACE_SNAP_LEN_DEREF32 | KTRACE_SNAP_HEAD_TAIL},
	{"libcrypto.so", "AES_cbc_encrypt", KTRACE_SNAP_EXIT, 1, 2, 0,
		KTRACE_SNAP_HEAD_TAIL},
	{"libz.so", "uncompress", KTRACE_SNAP_EXIT, 0, 1, 0,
		KTRACE_SNAP_LEN_DEREF64 | KTRACE_SNAP_HEAD_TAIL},
};

static const char *base_of(const char *path) {
	const char *s = strrchr(path, '/');
	return s ? s + 1 : path;
}

static int32_t find_zygote64_pid(void) {
	DIR *dir = opendir("/proc");
	struct dirent *ent;
	int32_t found = 0;

	if (!dir)
		return 0;
	while ((ent = readdir(dir)) != NULL) {
		char *end = NULL;
		long pid = strtol(ent->d_name, &end, 10);
		char path[64];
		char cmd[64];
		int fd;
		ssize_t n;

		if (!end || *end != '\0' || pid <= 0)
			continue;
		snprintf(path, sizeof(path), "/proc/%ld/cmdline", pid);
		fd = open(path, O_RDONLY);
		if (fd < 0)
			continue;
		n = read(fd, cmd, sizeof(cmd) - 1u);
		close(fd);
		if (n <= 0)
			continue;
		cmd[n] = '\0';
		if (strcmp(cmd, "zygote64") == 0) {
			found = (int32_t)pid;
			break;
		}
	}
	closedir(dir);
	return found;
}

static int find_lib_in_maps(const char *maps_text, const char *lib_name,
	uint64_t *base_out, char *path_out, size_t path_size) {
	const char *p = maps_text;
	uint64_t best_base = 0;
	int found = 0;
	int has_zero_off = 0;

	if (!maps_text || !lib_name || !base_out || !path_out)
		return -1;

	while (*p) {
		const char *eol = strchr(p, '\n');
		size_t line_len = eol ? (size_t)(eol - p) : strlen(p);
		unsigned long long start = 0;
		unsigned long long end = 0;
		unsigned long long off = 0;
		char perms[8];
		char line[1024];

		if (line_len > 0 && line_len < sizeof(line)) {
			memcpy(line, p, line_len);
			line[line_len] = '\0';
			if (sscanf(line, "%llx-%llx %7s %llx", &start, &end, perms, &off) == 4) {
				char *slash = strchr(line, '/');
				if (slash && !strstr(slash, " (deleted)")) {
					size_t plen = strlen(slash);
					while (plen > 0 && (slash[plen - 1u] == '\r' || slash[plen - 1u] == ' '))
						slash[--plen] = '\0';
					if (strcmp(base_of(slash), lib_name) == 0 && start >= off) {
						uint64_t cand = (uint64_t)(start - off);
						if (!found || (off == 0 && !has_zero_off) ||
						    (off == 0 && cand < best_base) ||
						    (!has_zero_off && cand < best_base)) {
							best_base = cand;
							if (off == 0)
								has_zero_off = 1;
							snprintf(path_out, path_size, "%s", slash);
							found = 1;
						}
					}
				}
			}
		}
		p = eol ? eol + 1 : p + line_len;
	}

	if (!found)
		return -1;
	*base_out = best_base;
	return 0;
}

static struct kt_snap_lib_cache *load_lib_cache(struct kt_snap_lib_cache *cache,
	uint32_t *cache_count, const char *sym_dir, const char *maps_text,
	const char *lib_name) {
	uint32_t i;
	struct kt_snap_lib_cache *entry;
	char so_path[KT_KSYM_MAX_PATH];
	uint64_t base_va = 0;

	for (i = 0; i < *cache_count; i++) {
		if (strcmp(cache[i].so_name, lib_name) == 0)
			return cache[i].blob ? &cache[i] : NULL;
	}
	if (*cache_count >= KT_SNAP_CACHE_LIBS)
		return NULL;

	entry = &cache[(*cache_count)++];
	memset(entry, 0, sizeof(*entry));
	snprintf(entry->so_name, sizeof(entry->so_name), "%s", lib_name);
	entry->tried = 1;

	if (find_lib_in_maps(maps_text, lib_name, &base_va, so_path, sizeof(so_path)) != 0)
		return NULL;
	if (kt_symbols_ensure(sym_dir, so_path, lib_name, &entry->blob, &entry->blob_len) != 0)
		return NULL;
	entry->base_va = base_va;
	return entry;
}

static void add_rule_unique(struct ktrace_config_req *cfg,
	const struct ktrace_snap_rule *rule) {
	uint32_t i;

	if (!rule->target_va || !rule->when || cfg->snap_rule_count >= KTRACE_MAX_SNAP_RULES)
		return;
	for (i = 0; i < cfg->snap_rule_count; i++) {
		const struct ktrace_snap_rule *cur = &cfg->snap_rules[i];
		if (cur->target_va == rule->target_va && cur->when == rule->when &&
		    cur->ptr_reg == rule->ptr_reg && cur->len_reg == rule->len_reg &&
		    cur->flags == rule->flags)
			return;
	}
	cfg->snap_rules[cfg->snap_rule_count++] = *rule;
}

int kt_snaprules_populate(struct ktrace_config_req *cfg,
	const struct kt_options *o, const char *maps_text) {
	struct kt_maps_buf fallback_maps = {0};
	struct kt_snap_lib_cache cache[KT_SNAP_CACHE_LIBS];
	uint32_t cache_count = 0;
	char sym_dir[KT_KSYM_MAX_PATH];
	const char *maps = maps_text;
	uint32_t i;
	size_t b;

	if (!cfg || !o || (o->flags & KTRACE_CFG_NO_SNAP))
		return 0;

	cfg->snap_cap = o->snap_cap;
	cfg->snap_rule_count = 0;

	if (!maps || !maps[0]) {
		int32_t zpid = find_zygote64_pid();
		if (zpid > 0 && kt_capture_proc_maps(zpid, &fallback_maps) == 0)
			maps = fallback_maps.data;
	}
	if (!maps || !maps[0])
		return 0;
	if (kt_symbols_default_dir(sym_dir, sizeof(sym_dir)) != 0) {
		kt_maps_buf_free(&fallback_maps);
		return 0;
	}

	for (i = 0; i < o->snap_spec_count; i++) {
		const struct kt_snap_spec *s = &o->snap_specs[i];
		struct kt_snap_lib_cache *lib = load_lib_cache(cache, &cache_count,
			sym_dir, maps, s->lib_name);
		uint32_t sym_off = 0;
		struct ktrace_snap_rule r;

		if (!lib || kt_symbols_lookup(lib->blob, lib->blob_len, s->sym_name, &sym_off) != 0)
			continue;
		memset(&r, 0, sizeof(r));
		r.target_va = lib->base_va + (uint64_t)sym_off;
		r.max_bytes = s->max_bytes;
		r.when = s->when;
		r.ptr_reg = s->ptr_reg;
		r.len_reg = s->len_reg;
		r.mul_reg = s->mul_reg;
		r.flags = s->flags;
		add_rule_unique(cfg, &r);
	}

	for (b = 0; b < sizeof(g_builtin_snaps) / sizeof(g_builtin_snaps[0]); b++) {
		const struct kt_snap_builtin *bi = &g_builtin_snaps[b];
		struct kt_snap_lib_cache *lib = load_lib_cache(cache, &cache_count,
			sym_dir, maps, bi->lib_name);
		uint32_t sym_off = 0;
		struct ktrace_snap_rule r;

		if (!lib || kt_symbols_lookup(lib->blob, lib->blob_len, bi->sym_name, &sym_off) != 0)
			continue;
		memset(&r, 0, sizeof(r));
		r.target_va = lib->base_va + (uint64_t)sym_off;
		r.max_bytes = o->snap_cap;
		r.when = bi->when;
		r.ptr_reg = bi->ptr_reg;
		r.len_reg = bi->len_reg;
		r.mul_reg = bi->mul_reg;
		r.flags = bi->flags;
		add_rule_unique(cfg, &r);
	}

	for (i = 0; i < cache_count; i++)
		free(cache[i].blob);
	kt_maps_buf_free(&fallback_maps);
	return 0;
}

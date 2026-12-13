#include "symbols.h"
#include "io.h"

#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

static const char *const g_sys_libs[] = {
	"libc.so",
	"libm.so",
	"libdl.so",
	"liblog.so",
	"libc++.so",
	"linker64",
	"libart.so",
	"libnativehelper.so",
	"libandroid.so",
	"libandroid_runtime.so",
	"libbinder.so",
	"libbinder_ndk.so",
	"libutils.so",
	"libbase.so",
	"libcrypto.so",
	"libssl.so",
	"libz.so",
	"libsqlite.so",
	"libEGL.so",
	"libGLESv2.so",
};

static const char *const g_sys_dirs[] = {
	"/apex/com.android.runtime/lib64/bionic",
	"/apex/com.android.art/lib64",
	"/apex/com.android.conscrypt/lib64",
	"/apex/com.android.i18n/lib64",
	"/system/lib64",
	"/system_ext/lib64",
	"/vendor/lib64",
	"/system/bin",
};

static int is_whitelisted_lib(const char *name) {
	size_t n = sizeof(g_sys_libs) / sizeof(g_sys_libs[0]);

	for (size_t i = 0; i < n; i++) {
		if (strcmp(name, g_sys_libs[i]) == 0)
			return 1;
	}
	return 0;
}

static int pread_exact(int fd, void *buf, size_t len, uint64_t off) {
	uint8_t *p = (uint8_t *)buf;
	size_t done = 0;

	while (done < len) {
		ssize_t n = pread(fd, p + done, len - done, (off_t)(off + done));
		if (n < 0) {
			if (errno == EINTR)
				continue;
			return -errno;
		}
		if (n == 0)
			return -EIO;
		done += (size_t)n;
	}
	return 0;
}

static int write_all(int fd, const uint8_t *buf, size_t len) {
	size_t done = 0;

	while (done < len) {
		ssize_t n = write(fd, buf + done, len - done);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			return -errno;
		}
		done += (size_t)n;
	}
	return 0;
}

static void sym_vec_free(struct kt_sym_vec *v) {
	if (!v)
		return;
	for (uint32_t i = 0; i < v->count; i++)
		free(v->items[i].name);
	free(v->items);
	v->items = NULL;
	v->count = 0;
	v->cap = 0;
}

static int sym_vec_push(struct kt_sym_vec *v, uint32_t offset, uint32_t size,
	uint32_t prio, const char *name) {
	if (v->count >= v->cap) {
		uint32_t next_cap = v->cap ? v->cap * 2u : 1024u;
		struct kt_sym_raw *next = (struct kt_sym_raw *)realloc(
			v->items, (size_t)next_cap * sizeof(*next));
		if (!next)
			return -ENOMEM;
		v->items = next;
		v->cap = next_cap;
	}
	char *dup = strdup(name);
	if (!dup)
		return -ENOMEM;
	v->items[v->count].offset = offset;
	v->items[v->count].size = size;
	v->items[v->count].prio = prio;
	v->items[v->count].name = dup;
	v->count++;
	return 0;
}

static int cmp_sym_raw(const void *a, const void *b) {
	const struct kt_sym_raw *sa = (const struct kt_sym_raw *)a;
	const struct kt_sym_raw *sb = (const struct kt_sym_raw *)b;

	if (sa->offset != sb->offset)
		return sa->offset < sb->offset ? -1 : 1;
	if (sa->prio != sb->prio)
		return sa->prio < sb->prio ? -1 : 1;
	if (sa->size != sb->size)
		return sa->size > sb->size ? -1 : 1;
	return strcmp(sa->name, sb->name);
}

static int read_min_load_vaddr(int fd, const struct kt_sym_elf64_ehdr *eh,
	uint64_t *out_min) {
	uint64_t min_va = UINT64_MAX;
	int found = 0;

	if (eh->e_phentsize < sizeof(struct kt_sym_elf64_phdr) || eh->e_phnum == 0) {
		*out_min = 0;
		return 0;
	}
	for (uint16_t i = 0; i < eh->e_phnum; i++) {
		struct kt_sym_elf64_phdr ph;
		uint64_t off = eh->e_phoff + (uint64_t)i * eh->e_phentsize;
		if (pread_exact(fd, &ph, sizeof(ph), off) != 0)
			return -EIO;
		if (ph.p_type == KT_ELF_PT_LOAD_SYM) {
			uint64_t aligned = ph.p_vaddr & ~0xFFFULL;
			if (!found || aligned < min_va) {
				min_va = aligned;
				found = 1;
			}
		}
	}
	*out_min = found ? min_va : 0;
	return 0;
}

static int collect_sym_section(int fd, const struct kt_sym_elf64_shdr *sym_sh,
	const struct kt_sym_elf64_shdr *str_sh, uint64_t min_vaddr,
	uint32_t prio, struct kt_sym_vec *vec) {
	if (sym_sh->sh_entsize != sizeof(struct kt_sym_elf64_sym))
		return 0;
	if (sym_sh->sh_size == 0 || sym_sh->sh_size > KT_KSYM_MAX_SYMTAB_BYTES)
		return 0;
	if (str_sh->sh_size == 0 || str_sh->sh_size > KT_KSYM_MAX_STRTAB_BYTES)
		return 0;

	uint32_t sym_count = (uint32_t)(sym_sh->sh_size / sizeof(struct kt_sym_elf64_sym));
	struct kt_sym_elf64_sym *syms = (struct kt_sym_elf64_sym *)malloc((size_t)sym_sh->sh_size);
	char *strs = (char *)malloc((size_t)str_sh->sh_size + 1u);
	if (!syms || !strs) {
		free(syms);
		free(strs);
		return -ENOMEM;
	}

	int rc = pread_exact(fd, syms, (size_t)sym_sh->sh_size, sym_sh->sh_offset);
	if (rc == 0)
		rc = pread_exact(fd, strs, (size_t)str_sh->sh_size, str_sh->sh_offset);
	if (rc != 0) {
		free(syms);
		free(strs);
		return rc;
	}
	strs[str_sh->sh_size] = '\0';

	for (uint32_t i = 0; i < sym_count; i++) {
		uint8_t stype = syms[i].st_info & 0x0Fu;
		if (stype != KT_ELF_STT_FUNC && stype != KT_ELF_STT_GNU_IFUNC)
			continue;
		if (syms[i].st_shndx == 0 || syms[i].st_value < min_vaddr)
			continue;
		uint64_t rel = syms[i].st_value - min_vaddr;
		if (rel > 0xFFFFFFFFULL || syms[i].st_name >= str_sh->sh_size)
			continue;
		const char *name = strs + syms[i].st_name;
		if (!name[0])
			continue;
		uint32_t sz = syms[i].st_size > 0xFFFFFFFFULL ?
			0xFFFFFFFFu : (uint32_t)syms[i].st_size;
		rc = sym_vec_push(vec, (uint32_t)rel, sz, prio, name);
		if (rc != 0)
			break;
	}

	free(syms);
	free(strs);
	return rc;
}

static int build_ksym_blob(const char *so_path, const char *so_name,
	const struct stat *st, uint8_t **out_buf, size_t *out_len) {
	int fd = open(so_path, O_RDONLY);
	if (fd < 0)
		return -errno;

	struct kt_sym_elf64_ehdr eh;
	int rc = pread_exact(fd, &eh, sizeof(eh), 0);
	if (rc != 0) {
		close(fd);
		return rc;
	}
	if (memcmp(eh.e_ident, "\x7f""ELF", 4) != 0 ||
	    eh.e_ident[4] != 2 || eh.e_ident[5] != 1 ||
	    eh.e_machine != KT_ELF_EM_AARCH64) {
		close(fd);
		return -EINVAL;
	}
	if (eh.e_shoff == 0 || eh.e_shnum == 0 ||
	    eh.e_shentsize < sizeof(struct kt_sym_elf64_shdr)) {
		close(fd);
		return -ENOENT;
	}

	uint64_t min_vaddr = 0;
	rc = read_min_load_vaddr(fd, &eh, &min_vaddr);
	if (rc != 0) {
		close(fd);
		return rc;
	}

	struct kt_sym_elf64_shdr *shdrs = (struct kt_sym_elf64_shdr *)calloc(
		eh.e_shnum, sizeof(*shdrs));
	if (!shdrs) {
		close(fd);
		return -ENOMEM;
	}
	for (uint16_t i = 0; i < eh.e_shnum; i++) {
		uint64_t off = eh.e_shoff + (uint64_t)i * eh.e_shentsize;
		rc = pread_exact(fd, &shdrs[i], sizeof(shdrs[i]), off);
		if (rc != 0) {
			free(shdrs);
			close(fd);
			return rc;
		}
	}

	struct kt_sym_vec vec;
	memset(&vec, 0, sizeof(vec));

	for (uint16_t i = 0; i < eh.e_shnum; i++) {
		uint32_t t = shdrs[i].sh_type;
		if ((t == KT_ELF_SHT_SYMTAB || t == KT_ELF_SHT_DYNSYM) &&
		    shdrs[i].sh_link < eh.e_shnum) {
			uint32_t prio = (t == KT_ELF_SHT_SYMTAB) ? 0u : 1u;
			rc = collect_sym_section(fd, &shdrs[i], &shdrs[shdrs[i].sh_link],
				min_vaddr, prio, &vec);
			if (rc != 0)
				break;
		}
	}
	free(shdrs);
	close(fd);

	if (rc != 0) {
		sym_vec_free(&vec);
		return rc;
	}
	if (vec.count == 0) {
		sym_vec_free(&vec);
		return -ENOENT;
	}

	qsort(vec.items, vec.count, sizeof(vec.items[0]), cmp_sym_raw);

	uint32_t unique_count = 0;
	size_t strtab_size = 0;
	for (uint32_t i = 0; i < vec.count; i++) {
		if (unique_count > 0 && vec.items[i].offset == vec.items[unique_count - 1u].offset) {
			free(vec.items[i].name);
			continue;
		}
		if (unique_count != i)
			vec.items[unique_count] = vec.items[i];
		strtab_size += strlen(vec.items[unique_count].name) + 1u;
		unique_count++;
	}
	vec.count = unique_count;

	size_t entries_bytes = (size_t)unique_count * sizeof(struct kt_ksym_entry);
	size_t total_len = sizeof(struct kt_ksym_header) + entries_bytes + strtab_size;
	uint8_t *blob = (uint8_t *)calloc(1u, total_len);
	if (!blob) {
		sym_vec_free(&vec);
		return -ENOMEM;
	}

	struct kt_ksym_header *hdr = (struct kt_ksym_header *)blob;
	hdr->magic = KT_KSYM_MAGIC;
	hdr->version = KT_KSYM_VERSION;
	hdr->src_size = (uint64_t)st->st_size;
	hdr->src_mtime = (int64_t)st->st_mtime;
	hdr->sym_count = unique_count;
	hdr->strtab_size = (uint32_t)strtab_size;
	snprintf(hdr->so_name, sizeof(hdr->so_name), "%s", so_name);

	struct kt_ksym_entry *entries = (struct kt_ksym_entry *)(blob + sizeof(*hdr));
	char *str_out = (char *)(blob + sizeof(*hdr) + entries_bytes);
	uint32_t str_pos = 0;

	for (uint32_t i = 0; i < unique_count; i++) {
		size_t nlen = strlen(vec.items[i].name) + 1u;
		entries[i].offset = vec.items[i].offset;
		entries[i].size = vec.items[i].size;
		entries[i].name_off = str_pos;
		entries[i].flags = 0;
		memcpy(str_out + str_pos, vec.items[i].name, nlen);
		str_pos += (uint32_t)nlen;
	}

	sym_vec_free(&vec);
	*out_buf = blob;
	*out_len = total_len;
	return 0;
}

static int load_cached_ksym(const char *cache_path, const struct stat *src_st,
	uint8_t **out_buf, size_t *out_len) {
	int fd = open(cache_path, O_RDONLY);
	if (fd < 0)
		return -errno;

	struct stat cst;
	if (fstat(fd, &cst) != 0 || cst.st_size < (off_t)sizeof(struct kt_ksym_header)) {
		close(fd);
		return -EINVAL;
	}

	size_t flen = (size_t)cst.st_size;
	uint8_t *buf = (uint8_t *)malloc(flen);
	if (!buf) {
		close(fd);
		return -ENOMEM;
	}

	int rc = pread_exact(fd, buf, flen, 0);
	close(fd);
	if (rc != 0) {
		free(buf);
		return rc;
	}

	const struct kt_ksym_header *hdr = (const struct kt_ksym_header *)buf;
	size_t expected = sizeof(*hdr) +
		(size_t)hdr->sym_count * sizeof(struct kt_ksym_entry) +
		(size_t)hdr->strtab_size;
	if (hdr->magic != KT_KSYM_MAGIC || hdr->version != KT_KSYM_VERSION ||
	    hdr->src_size != (uint64_t)src_st->st_size ||
	    hdr->src_mtime != (int64_t)src_st->st_mtime ||
	    expected != flen) {
		free(buf);
		return -ESTALE;
	}

	*out_buf = buf;
	*out_len = flen;
	return 0;
}

static void save_cached_ksym(const char *sym_dir, const char *cache_path,
	const uint8_t *buf, size_t len) {
	char tmp_path[KT_KSYM_MAX_PATH + 32u];

	mkdir(sym_dir, 0755);
	snprintf(tmp_path, sizeof(tmp_path), "%s.tmp.%d", cache_path, (int)getpid());
	int fd = open(tmp_path, O_WRONLY | O_CREAT | O_TRUNC, 0644);
	if (fd < 0)
		return;
	if (write_all(fd, buf, len) == 0) {
		close(fd);
		rename(tmp_path, cache_path);
	} else {
		close(fd);
		unlink(tmp_path);
	}
}

int kt_symbols_default_dir(char *out, size_t out_size) {
	char exe[KT_KSYM_MAX_PATH];
	ssize_t n;

	if (!out || out_size < 16u)
		return -EINVAL;
	n = readlink("/proc/self/exe", exe, sizeof(exe) - 1u);
	if (n > 0) {
		exe[n] = '\0';
		char *slash = strrchr(exe, '/');
		if (slash) {
			*slash = '\0';
			snprintf(out, out_size, "%s/symbols", exe);
			return 0;
		}
	}
	snprintf(out, out_size, "./symbols");
	return 0;
}

uint32_t kt_symbols_find_in_maps(const char *maps_text,
	struct kt_sym_target *out, uint32_t max_out) {
	uint32_t count = 0;
	const char *p = maps_text;

	if (!maps_text || !out || max_out == 0)
		return 0;

	while (*p && count < max_out) {
		const char *eol = strchr(p, '\n');
		size_t line_len = eol ? (size_t)(eol - p) : strlen(p);
		const char *slash = NULL;

		for (size_t i = 0; i < line_len; i++) {
			if (p[i] == '/') {
				slash = p + i;
				break;
			}
		}
		if (slash) {
			size_t plen = (size_t)((p + line_len) - slash);
			while (plen > 0 && (slash[plen - 1u] == '\r' || slash[plen - 1u] == ' '))
				plen--;
			if (plen > 0 && plen < KT_KSYM_MAX_PATH) {
				char full[KT_KSYM_MAX_PATH];
				memcpy(full, slash, plen);
				full[plen] = '\0';
				if (!strstr(full, " (deleted)")) {
					const char *base = kt_path_basename(full);
					if (is_whitelisted_lib(base)) {
						int dup = 0;
						for (uint32_t j = 0; j < count; j++) {
							if (strcmp(out[j].so_name, base) == 0) {
								dup = 1;
								break;
							}
						}
						if (!dup) {
							snprintf(out[count].so_name,
								sizeof(out[count].so_name), "%s", base);
							snprintf(out[count].path,
								sizeof(out[count].path), "%s", full);
							count++;
						}
					}
				}
			}
		}
		p = eol ? eol + 1 : p + line_len;
	}
	return count;
}

int kt_symbols_ensure(const char *sym_dir, const char *so_path,
	const char *so_name, uint8_t **out_buf, size_t *out_len) {
	struct stat st;
	char cache_path[KT_KSYM_MAX_PATH];

	if (!sym_dir || !so_path || !so_name || !out_buf || !out_len)
		return -EINVAL;
	if (stat(so_path, &st) != 0)
		return -errno;

	snprintf(cache_path, sizeof(cache_path), "%s/%s.ksym", sym_dir, so_name);
	if (load_cached_ksym(cache_path, &st, out_buf, out_len) == 0)
		return 0;

	int rc = build_ksym_blob(so_path, so_name, &st, out_buf, out_len);
	if (rc != 0)
		return rc;
	save_cached_ksym(sym_dir, cache_path, *out_buf, *out_len);
	return 0;
}

int kt_symbols_lookup(const uint8_t *blob, size_t len,
	const char *sym_name, uint32_t *out_off) {
	const struct kt_ksym_header *hdr;
	const struct kt_ksym_entry *entries;
	const char *strtab;
	size_t entries_bytes;
	size_t strtab_off;
	uint32_t i;

	if (!blob || !sym_name || !out_off || len < sizeof(*hdr))
		return -EINVAL;
	hdr = (const struct kt_ksym_header *)blob;
	if (hdr->magic != KT_KSYM_MAGIC || hdr->version != KT_KSYM_VERSION)
		return -EINVAL;
	entries_bytes = (size_t)hdr->sym_count * sizeof(*entries);
	strtab_off = sizeof(*hdr) + entries_bytes;
	if (strtab_off + (size_t)hdr->strtab_size > len)
		return -EINVAL;
	entries = (const struct kt_ksym_entry *)(blob + sizeof(*hdr));
	strtab = (const char *)(blob + strtab_off);
	for (i = 0; i < hdr->sym_count; i++) {
		uint32_t noff = entries[i].name_off;
		if (noff < hdr->strtab_size && strcmp(strtab + noff, sym_name) == 0) {
			*out_off = entries[i].offset;
			return 0;
		}
	}
	return -ENOENT;
}

int kt_symbols_init_system(const char *sym_dir) {
	size_t lib_count = sizeof(g_sys_libs) / sizeof(g_sys_libs[0]);
	size_t dir_count = sizeof(g_sys_dirs) / sizeof(g_sys_dirs[0]);
	uint32_t cached = 0;
	size_t total_bytes = 0;

	if (!sym_dir)
		return -EINVAL;
	mkdir(sym_dir, 0755);

	for (size_t i = 0; i < lib_count; i++) {
		const char *name = g_sys_libs[i];
		for (size_t d = 0; d < dir_count; d++) {
			char full[KT_KSYM_MAX_PATH];
			struct stat st;
			snprintf(full, sizeof(full), "%s/%s", g_sys_dirs[d], name);
			if (stat(full, &st) != 0 || !S_ISREG(st.st_mode))
				continue;
			uint8_t *blob = NULL;
			size_t len = 0;
			if (kt_symbols_ensure(sym_dir, full, name, &blob, &len) == 0) {
				const struct kt_ksym_header *h = (const struct kt_ksym_header *)blob;
				printf("cached %-24s syms=%-6u bytes=%-8zu (%s)\n",
					name, h->sym_count, len, full);
				free(blob);
				cached++;
				total_bytes += len;
				break;
			}
		}
	}

	printf("sym-init done: dir=%s libs=%u total=%zu bytes\n",
		sym_dir, cached, total_bytes);
	return 0;
}

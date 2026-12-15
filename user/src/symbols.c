#include "symbols.h"
#include "io.h"

#include <elf.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>
#include <xz.h>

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
	size_t bytes = strlen(name) + 1u;
	if (bytes > KT_KSYM_MAX_STRTAB_BYTES - v->name_bytes ||
	    v->count >= KT_KSYM_MAX_SYMTAB_BYTES / sizeof(struct kt_sym_raw))
		return -EFBIG;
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
	v->name_bytes += bytes;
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

static const uint8_t *slice(struct kt_sym_image image, uint64_t off, uint64_t len) {
	if (off > image.size || len > image.size - off)
		return NULL;
	return image.data + off;
}

static uint64_t min_load_vaddr(struct kt_sym_image image, const Elf64_Ehdr *eh) {
	uint64_t min_va = UINT64_MAX;
	if (eh->e_phentsize < sizeof(Elf64_Phdr) ||
	    !slice(image, eh->e_phoff, (uint64_t)eh->e_phnum * eh->e_phentsize))
		return 0;
	for (uint16_t i = 0; i < eh->e_phnum; i++) {
		Elf64_Phdr ph;
		memcpy(&ph, image.data + eh->e_phoff + (size_t)i * eh->e_phentsize, sizeof(ph));
		if (ph.p_type == PT_LOAD && ph.p_vaddr < min_va)
			min_va = ph.p_vaddr & ~0xfffULL;
	}
	return min_va == UINT64_MAX ? 0 : min_va;
}

static const char *string_at(const uint8_t *strs, size_t size, uint32_t off) {
	if (!strs || off >= size || !strs[off] || !memchr(strs + off, 0, size - off))
		return NULL;
	return (const char *)strs + off;
}

static int collect_section(struct kt_sym_image image, const Elf64_Shdr *sh,
	const Elf64_Shdr *str, uint64_t base, uint32_t prio, struct kt_sym_vec *vec) {
	if (sh->sh_entsize != sizeof(Elf64_Sym) ||
	    sh->sh_size > KT_KSYM_MAX_SYMTAB_BYTES || str->sh_size > KT_KSYM_MAX_STRTAB_BYTES)
		return 0;
	const uint8_t *syms = slice(image, sh->sh_offset, sh->sh_size);
	const uint8_t *strs = slice(image, str->sh_offset, str->sh_size);
	if (!syms || !strs)
		return 0;

	for (size_t i = 0; i + sizeof(Elf64_Sym) <= sh->sh_size; i += sh->sh_entsize) {
		Elf64_Sym sym;
		memcpy(&sym, syms + i, sizeof(sym));
		uint8_t type = ELF64_ST_TYPE(sym.st_info);
		if ((type != STT_FUNC && type != STT_GNU_IFUNC) ||
		    sym.st_shndx == SHN_UNDEF || sym.st_value < base || sym.st_value - base > UINT32_MAX)
			continue;
		const char *name = string_at(strs, str->sh_size, sym.st_name);
		if (!name)
			continue;
		uint32_t size = sym.st_size > UINT32_MAX ? UINT32_MAX : (uint32_t)sym.st_size;
		int rc = sym_vec_push(vec, (uint32_t)(sym.st_value - base), size, prio, name);
		if (rc)
			return rc;
	}
	return 0;
}

static void init_crc(void) {
	xz_crc32_init();
	xz_crc64_init();
}

static uint8_t *decode_debug(struct kt_sym_image image, const Elf64_Shdr *sh,
	size_t *size) {
	static pthread_once_t once = PTHREAD_ONCE_INIT;
	struct xz_buf buf = { .in = slice(image, sh->sh_offset, sh->sh_size), .in_size = sh->sh_size };
	if (!buf.in || !buf.in_size || buf.in_size > KT_KSYM_MAX_DEBUG_BYTES)
		return NULL;
	pthread_once(&once, init_crc);
	struct xz_dec *decoder = xz_dec_init(XZ_DYNALLOC, KT_KSYM_MAX_DEBUG_BYTES);
	if (!decoder)
		return NULL;
	for (size_t cap = 256u << 10; cap <= KT_KSYM_MAX_DEBUG_BYTES; cap *= 2) {
		uint8_t *out = realloc(buf.out, cap);
		if (!out)
			break;
		buf.out = out;
		buf.out_size = cap;
		enum xz_ret rc = xz_dec_run(decoder, &buf);
		if (rc == XZ_STREAM_END && buf.in_pos == buf.in_size) {
			xz_dec_end(decoder);
			*size = buf.out_pos;
			return out;
		}
		if (rc != XZ_OK || buf.out_pos != cap)
			break;
	}
	xz_dec_end(decoder);
	free(buf.out);
	return NULL;
}

static int collect_elf(struct kt_sym_image image, struct kt_sym_vec *vec, const uint64_t *outer_base) {
	Elf64_Ehdr eh;
	if (image.size < sizeof(eh))
		return -EINVAL;
	memcpy(&eh, image.data, sizeof(eh));
	if (memcmp(eh.e_ident, ELFMAG, SELFMAG) != 0 ||
	    eh.e_ident[EI_CLASS] != ELFCLASS64 || eh.e_ident[EI_DATA] != ELFDATA2LSB ||
	    eh.e_machine != EM_AARCH64)
		return -EINVAL;
	if (!eh.e_shoff || !eh.e_shnum || eh.e_shentsize < sizeof(Elf64_Shdr) ||
	    !slice(image, eh.e_shoff, (uint64_t)eh.e_shnum * eh.e_shentsize))
		return -ENOENT;

	uint64_t base = outer_base ? *outer_base : min_load_vaddr(image, &eh);
	Elf64_Shdr *sections = calloc(eh.e_shnum, sizeof(*sections));
	if (!sections)
		return -ENOMEM;
	for (uint16_t i = 0; i < eh.e_shnum; i++)
		memcpy(&sections[i], image.data + eh.e_shoff + (size_t)i * eh.e_shentsize, sizeof(*sections));

	int rc = 0;
	for (uint16_t i = 0; i < eh.e_shnum; i++) {
		const Elf64_Shdr *sh = &sections[i];
		if ((sh->sh_type != SHT_SYMTAB && sh->sh_type != SHT_DYNSYM) ||
		    sh->sh_link >= eh.e_shnum)
			continue;
		uint32_t prio = (outer_base ? KT_KSYM_DEBUG_PRIO : 0) + (sh->sh_type == SHT_DYNSYM);
		rc = collect_section(image, sh, &sections[sh->sh_link], base, prio, vec);
		if (rc)
			break;
	}
	if (!rc && !outer_base && eh.e_shstrndx < eh.e_shnum) {
		const Elf64_Shdr *str = &sections[eh.e_shstrndx];
		const uint8_t *names = slice(image, str->sh_offset, str->sh_size);
		for (uint16_t i = 0; i < eh.e_shnum; i++) {
			const char *name = string_at(names, str->sh_size, sections[i].sh_name);
			if (!name || strcmp(name, ".gnu_debugdata"))
				continue;
			size_t len = 0;
			uint8_t *debug = decode_debug(image, &sections[i], &len);
			if (debug) {
				uint32_t before = vec->count;
				if (collect_elf((struct kt_sym_image){ debug, len }, vec, &base)) {
					while (vec->count > before)
						free(vec->items[--vec->count].name);
				}
				free(debug);
			}
			break;
		}
	}
	free(sections);
	return rc;
}

static int build_ksym_blob(const char *so_path, const char *so_name,
	const struct stat *st, uint8_t **out_buf, size_t *out_len) {
	if (!S_ISREG(st->st_mode) || st->st_size <= 0)
		return -EINVAL;
	int fd = open(so_path, O_RDONLY);
	if (fd < 0)
		return -errno;
	void *data = mmap(NULL, st->st_size, PROT_READ, MAP_PRIVATE, fd, 0);
	int rc = data == MAP_FAILED ? -errno : 0;
	close(fd);
	if (rc)
		return rc;
	struct kt_sym_vec vec = {0};
	rc = collect_elf((struct kt_sym_image){ data, st->st_size }, &vec, NULL);
	munmap(data, st->st_size);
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
		entries[i].flags = vec.items[i].prio >= KT_KSYM_DEBUG_PRIO ? KT_KSYM_DEBUG : 0;
		memcpy(str_out + str_pos, vec.items[i].name, nlen);
		str_pos += (uint32_t)nlen;
	}

	sym_vec_free(&vec);
	*out_buf = blob;
	*out_len = total_len;
	return 0;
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

	snprintf(cache_path, sizeof(cache_path), "%s/%s.v2.ksym", sym_dir, so_name);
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
		if (!(entries[i].flags & KT_KSYM_DEBUG) && noff < hdr->strtab_size &&
		    strcmp(strtab + noff, sym_name) == 0) {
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

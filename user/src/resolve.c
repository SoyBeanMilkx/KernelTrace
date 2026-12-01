#include "resolve.h"

#include <ctype.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#define KT_ELF_PT_LOAD 1u
#define KT_ELF_PT_DYNAMIC 2u
#define KT_ELF_PF_X 1u
#define KT_ELF_SHT_SYMTAB 2u
#define KT_ELF_SHT_DYNSYM 11u
#define KT_ELF_DT_NULL 0
#define KT_ELF_DT_HASH 4
#define KT_ELF_DT_STRTAB 5
#define KT_ELF_DT_SYMTAB 6
#define KT_ELF_DT_RELA 7
#define KT_ELF_DT_RELASZ 8
#define KT_ELF_DT_RELAENT 9
#define KT_ELF_DT_STRSZ 10
#define KT_ELF_DT_SYMENT 11
#define KT_ELF_DT_INIT 12
#define KT_ELF_DT_INIT_ARRAY 25
#define KT_ELF_DT_INIT_ARRAYSZ 27
#define KT_ELF_DT_GNU_HASH 0x6ffffef5
#define KT_ELF_R_AARCH64_RELATIVE 1027u

struct kt_elf64_ehdr {
	uint8_t e_ident[16];
	uint16_t e_type;
	uint16_t e_machine;
	uint32_t e_version;
	uint64_t e_entry;
	uint64_t e_phoff;
	uint64_t e_shoff;
	uint32_t e_flags;
	uint16_t e_ehsize;
	uint16_t e_phentsize;
	uint16_t e_phnum;
	uint16_t e_shentsize;
	uint16_t e_shnum;
	uint16_t e_shstrndx;
};

struct kt_elf64_phdr {
	uint32_t p_type;
	uint32_t p_flags;
	uint64_t p_offset;
	uint64_t p_vaddr;
	uint64_t p_paddr;
	uint64_t p_filesz;
	uint64_t p_memsz;
	uint64_t p_align;
};

struct kt_elf64_shdr {
	uint32_t sh_name;
	uint32_t sh_type;
	uint64_t sh_flags;
	uint64_t sh_addr;
	uint64_t sh_offset;
	uint64_t sh_size;
	uint32_t sh_link;
	uint32_t sh_info;
	uint64_t sh_addralign;
	uint64_t sh_entsize;
};

struct kt_elf64_sym {
	uint32_t st_name;
	uint8_t st_info;
	uint8_t st_other;
	uint16_t st_shndx;
	uint64_t st_value;
	uint64_t st_size;
};

struct kt_elf64_dyn {
	int64_t d_tag;
	uint64_t d_val;
};

struct kt_elf64_rela {
	uint64_t r_offset;
	uint64_t r_info;
	int64_t r_addend;
};

static uint16_t rd_u16(const uint8_t *p) {
	return (uint16_t)p[0] | ((uint16_t)p[1] << 8);
}

static uint32_t rd_u32(const uint8_t *p) {
	return (uint32_t)p[0] |
		((uint32_t)p[1] << 8) |
		((uint32_t)p[2] << 16) |
		((uint32_t)p[3] << 24);
}

static const char *path_basename(const char *path) {
	const char *base = path;

	for (const char *p = path; *p; p++) {
		if (*p == '/')
			base = p + 1;
	}
	return base;
}

static int read_at(FILE *fp, uint64_t off, void *buf, size_t len) {
	if (fseeko(fp, (off_t)off, SEEK_SET) != 0)
		return -EIO;
	if (fread(buf, 1, len, fp) != len)
		return -EIO;
	return 0;
}

int kt_valid_pkg_name(const char *pkg) {
	if (!pkg || !pkg[0] || strlen(pkg) > 200u)
		return 0;
	for (const char *p = pkg; *p; p++) {
		unsigned char c = (unsigned char)*p;
		if (!isalnum(c) && c != '.' && c != '_' && c != '-')
			return 0;
	}
	return 1;
}

int kt_resolve_pkg_uid(const char *pkg, uint32_t *uid_out) {
	FILE *fp;
	char line[512];

	if (!kt_valid_pkg_name(pkg) || !uid_out)
		return -EINVAL;

	fp = fopen("/data/system/packages.list", "r");
	if (fp) {
		while (fgets(line, sizeof(line), fp)) {
			char name[256];
			unsigned int uid = 0;
			if (sscanf(line, "%255s %u", name, &uid) == 2 &&
			    strcmp(name, pkg) == 0) {
				*uid_out = (uint32_t)uid;
				fclose(fp);
				return 0;
			}
		}
		fclose(fp);
	}

	char cmd[320];
	snprintf(cmd, sizeof(cmd), "pm list packages -U %s 2>/dev/null", pkg);
	fp = popen(cmd, "r");
	if (!fp)
		return -errno;

	int rc = -ENOENT;
	while (fgets(line, sizeof(line), fp)) {
		char name[256];
		unsigned int uid = 0;
		if (sscanf(line, "package:%255s uid:%u", name, &uid) == 2 &&
		    strcmp(name, pkg) == 0) {
			*uid_out = (uint32_t)uid;
			rc = 0;
			break;
		}
	}
	pclose(fp);
	return rc;
}

static int find_zip_stored_entry(FILE *fp, const char *entry_name,
	uint64_t *data_off_out) {
	if (fseeko(fp, 0, SEEK_END) != 0)
		return -EIO;
	off_t fsize = ftello(fp);
	if (fsize < 22)
		return -EINVAL;

	size_t tail_len = (size_t)(fsize > 65557 ? 65557 : fsize);
	uint8_t *tail = (uint8_t *)malloc(tail_len);
	if (!tail)
		return -ENOMEM;

	if (read_at(fp, (uint64_t)fsize - tail_len, tail, tail_len) != 0) {
		free(tail);
		return -EIO;
	}

	int64_t eocd_pos = -1;
	for (int64_t i = (int64_t)tail_len - 22; i >= 0; i--) {
		if (rd_u32(tail + i) == 0x06054b50u) {
			eocd_pos = i;
			break;
		}
	}
	if (eocd_pos < 0) {
		free(tail);
		return -ENOENT;
	}

	uint32_t cd_size = rd_u32(tail + eocd_pos + 12);
	uint32_t cd_off = rd_u32(tail + eocd_pos + 16);
	free(tail);

	if ((uint64_t)cd_off + cd_size > (uint64_t)fsize || cd_size > 32u * 1024u * 1024u)
		return -EINVAL;

	uint8_t *cd = (uint8_t *)malloc(cd_size);
	if (!cd)
		return -ENOMEM;
	if (read_at(fp, cd_off, cd, cd_size) != 0) {
		free(cd);
		return -EIO;
	}

	size_t target_len = strlen(entry_name);
	size_t pos = 0;
	int rc = -ENOENT;
	while (pos + 46 <= cd_size) {
		if (rd_u32(cd + pos) != 0x02014b50u)
			break;
		uint16_t method = rd_u16(cd + pos + 10);
		uint16_t name_len = rd_u16(cd + pos + 28);
		uint16_t extra_len = rd_u16(cd + pos + 30);
		uint16_t comment_len = rd_u16(cd + pos + 32);
		uint32_t local_off = rd_u32(cd + pos + 42);
		size_t next_pos = pos + 46u + name_len + extra_len + comment_len;
		if (next_pos > cd_size)
			break;

		if (name_len == target_len &&
		    memcmp(cd + pos + 46, entry_name, target_len) == 0) {
			if (method != 0) {
				rc = -ENOTSUP;
				break;
			}
			uint8_t lh[30];
			if (read_at(fp, local_off, lh, sizeof(lh)) == 0 &&
			    rd_u32(lh) == 0x04034b50u) {
				uint16_t lh_name_len = rd_u16(lh + 26);
				uint16_t lh_extra_len = rd_u16(lh + 28);
				*data_off_out = (uint64_t)local_off + 30ULL +
					lh_name_len + lh_extra_len;
				rc = 0;
			} else {
				rc = -EIO;
			}
			break;
		}
		pos = next_pos;
	}

	free(cd);
	return rc;
}

static int parse_elf_loads(FILE *fp, uint64_t base_off, uint64_t page_size,
	struct kt_elf_info *out) {
	struct kt_elf64_ehdr eh;
	int found = 0;

	if (read_at(fp, base_off, &eh, sizeof(eh)) != 0)
		return -EIO;
	if (memcmp(eh.e_ident, "\x7f""ELF", 4) != 0 ||
	    eh.e_ident[4] != 2 || eh.e_ident[5] != 1 ||
	    eh.e_machine != 183u ||
	    eh.e_phentsize < sizeof(struct kt_elf64_phdr) ||
	    eh.e_phnum == 0 || eh.e_phnum > 128u)
		return -EINVAL;

	for (uint16_t i = 0; i < eh.e_phnum; i++) {
		struct kt_elf64_phdr ph;
		uint64_t ph_off = base_off + eh.e_phoff + (uint64_t)i * eh.e_phentsize;
		if (read_at(fp, ph_off, &ph, sizeof(ph)) != 0)
			return -EIO;
		if (ph.p_type != KT_ELF_PT_LOAD || !(ph.p_flags & KT_ELF_PF_X) || !ph.p_memsz)
			continue;

		uint64_t seg_va = ph.p_vaddr & ~(page_size - 1ULL);
		uint64_t seg_end = (ph.p_vaddr + ph.p_memsz + page_size - 1ULL) &
			~(page_size - 1ULL);
		uint64_t file_off = ph.p_offset & ~(page_size - 1ULL);

		if (out->range_count < KTRACE_MAX_RANGES) {
			out->rel_ranges[out->range_count].start = seg_va;
			out->rel_ranges[out->range_count].end = seg_end;
			out->range_count++;
		}
		if (ph.p_filesz > 0) {
			out->trigger_file_off = base_off + file_off;
			out->trigger_seg_vaddr = seg_va;
			found = 1;
		}
	}

	return found ? 0 : -ENOENT;
}

int kt_resolve_file_so(const char *path, const char *so_name,
	uint64_t page_size, struct kt_elf_info *out) {
	FILE *fp;
	uint8_t magic[4];
	uint64_t data_off = 0;
	int rc;

	if (!path || !path[0] || !out)
		return -EINVAL;
	if (!page_size)
		page_size = 4096ULL;

	memset(out, 0, sizeof(*out));
	fp = fopen(path, "rb");
	if (!fp)
		return -errno;

	if (fread(magic, 1, sizeof(magic), fp) != sizeof(magic)) {
		fclose(fp);
		return -EIO;
	}

	if (magic[0] == 'P' && magic[1] == 'K' && magic[2] == 3 && magic[3] == 4) {
		char entry[256];
		const char *base_so = so_name ? path_basename(so_name) : "";
		if (!base_so[0]) {
			fclose(fp);
			return -EINVAL;
		}
		snprintf(entry, sizeof(entry), "lib/arm64-v8a/%s", base_so);
		rc = find_zip_stored_entry(fp, entry, &data_off);
		if (rc != 0) {
			snprintf(entry, sizeof(entry), "lib/arm64/%s", base_so);
			rc = find_zip_stored_entry(fp, entry, &data_off);
		}
		if (rc != 0) {
			fclose(fp);
			return rc;
		}
	}

	rc = parse_elf_loads(fp, data_off, page_size, out);
	fclose(fp);
	if (rc != 0)
		return rc;

	out->file_base_off = data_off;
	snprintf(out->backing_path, sizeof(out->backing_path), "%s", path);
	snprintf(out->match_name, sizeof(out->match_name), "%s", path_basename(path));
	return 0;
}

int kt_resolve_pkg_so(const char *pkg, const char *so_name,
	uint64_t page_size, struct kt_elf_info *out) {
	char cmd[320];
	char line[640];
	char apks[16][512];
	uint32_t apk_count = 0;
	FILE *fp;
	const char *base_so;

	if (!kt_valid_pkg_name(pkg) || !so_name || !so_name[0] || !out)
		return -EINVAL;

	base_so = path_basename(so_name);
	snprintf(cmd, sizeof(cmd), "pm path %s 2>/dev/null", pkg);
	fp = popen(cmd, "r");
	if (!fp)
		return -errno;

	while (fgets(line, sizeof(line), fp) && apk_count < 16u) {
		size_t n = strlen(line);
		while (n > 0 && (line[n - 1] == '\n' || line[n - 1] == '\r'))
			line[--n] = '\0';
		if (strncmp(line, "package:", 8) == 0 && line[8]) {
			snprintf(apks[apk_count], sizeof(apks[apk_count]), "%s", line + 8);
			apk_count++;
		}
	}
	pclose(fp);

	if (!apk_count)
		return -ENOENT;

	char dir[512];
	snprintf(dir, sizeof(dir), "%s", apks[0]);
	char *slash = strrchr(dir, '/');
	if (slash) {
		*slash = '\0';
		char cand[640];
		snprintf(cand, sizeof(cand), "%s/lib/arm64/%s", dir, base_so);
		if (access(cand, R_OK) == 0 &&
		    kt_resolve_file_so(cand, base_so, page_size, out) == 0)
			return 0;
		snprintf(cand, sizeof(cand), "%s/lib/arm64-v8a/%s", dir, base_so);
		if (access(cand, R_OK) == 0 &&
		    kt_resolve_file_so(cand, base_so, page_size, out) == 0)
			return 0;
	}

	for (uint32_t i = 0; i < apk_count; i++) {
		if (kt_resolve_file_so(apks[i], base_so, page_size, out) == 0)
			return 0;
	}
	return -ENOENT;
}

static int vaddr_to_file_off(const struct kt_elf64_phdr *phdrs, uint16_t phnum,
	uint64_t vaddr, uint64_t *off_out) {
	for (uint16_t i = 0; i < phnum; i++) {
		if (phdrs[i].p_type != KT_ELF_PT_LOAD)
			continue;
		if (vaddr >= phdrs[i].p_vaddr &&
		    vaddr < phdrs[i].p_vaddr + phdrs[i].p_filesz) {
			*off_out = phdrs[i].p_offset + (vaddr - phdrs[i].p_vaddr);
			return 0;
		}
	}
	return -ENOENT;
}

static int search_sym_section(FILE *fp, uint64_t base_off,
	const struct kt_elf64_ehdr *eh, uint32_t sh_type,
	const char *sym_name, uint64_t *vaddr_out) {
	if (!eh->e_shoff || !eh->e_shnum || eh->e_shentsize < sizeof(struct kt_elf64_shdr))
		return -ENOENT;

	for (uint16_t i = 0; i < eh->e_shnum; i++) {
		struct kt_elf64_shdr sh;
		struct kt_elf64_shdr str_sh;
		if (read_at(fp, base_off + eh->e_shoff + (uint64_t)i * eh->e_shentsize,
			&sh, sizeof(sh)) != 0)
			continue;
		if (sh.sh_type != sh_type || sh.sh_entsize < sizeof(struct kt_elf64_sym) ||
		    sh.sh_link >= eh->e_shnum || !sh.sh_size)
			continue;
		if (read_at(fp, base_off + eh->e_shoff + (uint64_t)sh.sh_link * eh->e_shentsize,
			&str_sh, sizeof(str_sh)) != 0 || !str_sh.sh_size ||
		    str_sh.sh_size > 16u * 1024u * 1024u)
			continue;

		char *strtab = (char *)malloc((size_t)str_sh.sh_size + 1u);
		if (!strtab)
			return -ENOMEM;
		if (read_at(fp, base_off + str_sh.sh_offset, strtab,
			(size_t)str_sh.sh_size) != 0) {
			free(strtab);
			continue;
		}
		strtab[str_sh.sh_size] = '\0';

		uint64_t count = sh.sh_size / sh.sh_entsize;
		for (uint64_t j = 0; j < count; j++) {
			struct kt_elf64_sym sym;
			if (read_at(fp, base_off + sh.sh_offset + j * sh.sh_entsize,
				&sym, sizeof(sym)) != 0)
				break;
			if (sym.st_value && sym.st_name < str_sh.sh_size &&
			    strcmp(strtab + sym.st_name, sym_name) == 0) {
				*vaddr_out = sym.st_value;
				free(strtab);
				return 0;
			}
		}
		free(strtab);
	}
	return -ENOENT;
}

static int search_dynamic_sym(FILE *fp, uint64_t base_off,
	const struct kt_elf64_phdr *phdrs, uint16_t phnum,
	uint64_t symtab_va, uint64_t syment, uint64_t strtab_va, uint64_t strsz,
	uint64_t hash_va, uint64_t gnu_hash_va,
	const char *sym_name, uint64_t *vaddr_out) {
	uint64_t sym_off = 0;
	uint64_t str_off = 0;
	uint64_t sym_count = 0;

	if (!symtab_va || !strtab_va || !strsz || strsz > 16u * 1024u * 1024u)
		return -ENOENT;
	if (syment < sizeof(struct kt_elf64_sym))
		syment = sizeof(struct kt_elf64_sym);
	if (vaddr_to_file_off(phdrs, phnum, symtab_va, &sym_off) != 0 ||
	    vaddr_to_file_off(phdrs, phnum, strtab_va, &str_off) != 0)
		return -ENOENT;

	if (hash_va) {
		uint64_t h_off = 0;
		uint32_t hdr[2];
		if (vaddr_to_file_off(phdrs, phnum, hash_va, &h_off) == 0 &&
		    read_at(fp, base_off + h_off, hdr, sizeof(hdr)) == 0)
			sym_count = hdr[1];
	} else if (gnu_hash_va) {
		uint64_t g_off = 0;
		uint32_t gh[4];
		if (vaddr_to_file_off(phdrs, phnum, gnu_hash_va, &g_off) == 0 &&
		    read_at(fp, base_off + g_off, gh, sizeof(gh)) == 0 && gh[0] < 65536u) {
			uint32_t nbuckets = gh[0];
			uint32_t symoffset = gh[1];
			uint32_t bloom_size = gh[2];
			uint64_t buckets_off = g_off + 16ULL + (uint64_t)bloom_size * 8ULL;
			uint32_t max_sym = 0;
			for (uint32_t b = 0; b < nbuckets; b++) {
				uint32_t val = 0;
				if (read_at(fp, base_off + buckets_off + (uint64_t)b * 4ULL,
					&val, sizeof(val)) != 0)
					break;
				if (val > max_sym)
					max_sym = val;
			}
			if (max_sym >= symoffset) {
				uint64_t chains_off = buckets_off + (uint64_t)nbuckets * 4ULL;
				uint32_t idx = max_sym;
				for (uint32_t guard = 0; guard < 65536u; guard++) {
					uint32_t hval = 0;
					if (read_at(fp, base_off + chains_off +
						(uint64_t)(idx - symoffset) * 4ULL,
						&hval, sizeof(hval)) != 0)
						break;
					idx++;
					if (hval & 1u)
						break;
				}
				sym_count = idx;
			}
		}
	}

	if (!sym_count && strtab_va > symtab_va)
		sym_count = (strtab_va - symtab_va) / syment;
	if (!sym_count || sym_count > 262144u)
		return -ENOENT;

	char *strtab = (char *)malloc((size_t)strsz + 1u);
	if (!strtab)
		return -ENOMEM;
	if (read_at(fp, base_off + str_off, strtab, (size_t)strsz) != 0) {
		free(strtab);
		return -EIO;
	}
	strtab[strsz] = '\0';

	int rc = -ENOENT;
	for (uint64_t i = 0; i < sym_count; i++) {
		struct kt_elf64_sym sym;
		if (read_at(fp, base_off + sym_off + i * syment, &sym, sizeof(sym)) != 0)
			break;
		if (sym.st_value && sym.st_name < strsz &&
		    strcmp(strtab + sym.st_name, sym_name) == 0) {
			*vaddr_out = sym.st_value;
			rc = 0;
			break;
		}
	}
	free(strtab);
	return rc;
}

static int is_all_hex(const char *s) {
	if (!s || !s[0])
		return 0;
	for (const char *p = s; *p; p++) {
		if (!isxdigit((unsigned char)*p))
			return 0;
	}
	return 1;
}

int kt_resolve_elf_entry(const struct kt_elf_info *info,
	const char *entry_spec, uint64_t *vaddr_out) {
	if (!entry_spec || !entry_spec[0] || !vaddr_out)
		return -EINVAL;

	if (entry_spec[0] == '0' && (entry_spec[1] == 'x' || entry_spec[1] == 'X')) {
		char *endp = NULL;
		uint64_t v = strtoull(entry_spec, &endp, 16);
		if (endp && *endp == '\0') {
			*vaddr_out = v;
			return 0;
		}
		return -EINVAL;
	}

	if (!info || !info->backing_path[0]) {
		if (is_all_hex(entry_spec)) {
			*vaddr_out = strtoull(entry_spec, NULL, 16);
			return 0;
		}
		return -EINVAL;
	}

	FILE *fp = fopen(info->backing_path, "rb");
	if (!fp)
		return -errno;

	struct kt_elf64_ehdr eh;
	if (read_at(fp, info->file_base_off, &eh, sizeof(eh)) != 0 ||
	    eh.e_phnum == 0 || eh.e_phnum > 128u) {
		fclose(fp);
		return -EINVAL;
	}

	struct kt_elf64_phdr phdrs[128];
	uint64_t dyn_off = 0;
	uint64_t dyn_sz = 0;
	for (uint16_t i = 0; i < eh.e_phnum; i++) {
		if (read_at(fp, info->file_base_off + eh.e_phoff +
			(uint64_t)i * eh.e_phentsize, &phdrs[i], sizeof(phdrs[i])) != 0) {
			fclose(fp);
			return -EIO;
		}
		if (phdrs[i].p_type == KT_ELF_PT_DYNAMIC) {
			dyn_off = phdrs[i].p_offset;
			dyn_sz = phdrs[i].p_filesz;
		}
	}

	uint64_t dt_init = 0;
	uint64_t dt_init_array = 0;
	uint64_t dt_init_arraysz = 0;
	uint64_t dt_rela = 0;
	uint64_t dt_relasz = 0;
	uint64_t dt_relaent = sizeof(struct kt_elf64_rela);
	uint64_t dt_symtab = 0;
	uint64_t dt_syment = sizeof(struct kt_elf64_sym);
	uint64_t dt_strtab = 0;
	uint64_t dt_strsz = 0;
	uint64_t dt_hash = 0;
	uint64_t dt_gnu_hash = 0;

	if (dyn_sz >= sizeof(struct kt_elf64_dyn)) {
		uint64_t cnt = dyn_sz / sizeof(struct kt_elf64_dyn);
		for (uint64_t i = 0; i < cnt; i++) {
			struct kt_elf64_dyn d;
			if (read_at(fp, info->file_base_off + dyn_off + i * sizeof(d),
				&d, sizeof(d)) != 0 || d.d_tag == KT_ELF_DT_NULL)
				break;
			switch (d.d_tag) {
			case KT_ELF_DT_INIT: dt_init = d.d_val; break;
			case KT_ELF_DT_INIT_ARRAY: dt_init_array = d.d_val; break;
			case KT_ELF_DT_INIT_ARRAYSZ: dt_init_arraysz = d.d_val; break;
			case KT_ELF_DT_RELA: dt_rela = d.d_val; break;
			case KT_ELF_DT_RELASZ: dt_relasz = d.d_val; break;
			case KT_ELF_DT_RELAENT: dt_relaent = d.d_val; break;
			case KT_ELF_DT_SYMTAB: dt_symtab = d.d_val; break;
			case KT_ELF_DT_SYMENT: dt_syment = d.d_val; break;
			case KT_ELF_DT_STRTAB: dt_strtab = d.d_val; break;
			case KT_ELF_DT_STRSZ: dt_strsz = d.d_val; break;
			case KT_ELF_DT_HASH: dt_hash = d.d_val; break;
			case KT_ELF_DT_GNU_HASH: dt_gnu_hash = d.d_val; break;
			default: break;
			}
		}
	}

	if (strcmp(entry_spec, "init") == 0 || strcmp(entry_spec, ".init") == 0) {
		fclose(fp);
		if (!dt_init)
			return -ENOENT;
		*vaddr_out = dt_init;
		return 0;
	}

	if (strncmp(entry_spec, "init_array", 10) == 0 ||
	    strncmp(entry_spec, ".init_array", 11) == 0) {
		const char *p = strchr(entry_spec, '[');
		uint64_t idx = 0;
		if (p)
			idx = strtoull(p + 1, NULL, 10);
		if (!dt_init_array || (idx + 1ULL) * 8ULL > dt_init_arraysz) {
			fclose(fp);
			return -ENOENT;
		}
		uint64_t slot_va = dt_init_array + idx * 8ULL;

		if (dt_rela && dt_relasz && dt_relaent >= sizeof(struct kt_elf64_rela)) {
			uint64_t rela_off = 0;
			if (vaddr_to_file_off(phdrs, eh.e_phnum, dt_rela, &rela_off) == 0) {
				uint64_t rcnt = dt_relasz / dt_relaent;
				for (uint64_t i = 0; i < rcnt; i++) {
					struct kt_elf64_rela r;
					if (read_at(fp, info->file_base_off + rela_off + i * dt_relaent,
						&r, sizeof(r)) != 0)
						break;
					if (r.r_offset == slot_va &&
					    (uint32_t)r.r_info == KT_ELF_R_AARCH64_RELATIVE &&
					    r.r_addend > 0) {
						*vaddr_out = (uint64_t)r.r_addend;
						fclose(fp);
						return 0;
					}
				}
			}
		}

		uint64_t slot_off = 0;
		uint64_t val = 0;
		if (vaddr_to_file_off(phdrs, eh.e_phnum, slot_va, &slot_off) == 0 &&
		    read_at(fp, info->file_base_off + slot_off, &val, sizeof(val)) == 0 &&
		    val != 0) {
			*vaddr_out = val;
			fclose(fp);
			return 0;
		}
		fclose(fp);
		return -ENOENT;
	}

	int rc = search_sym_section(fp, info->file_base_off, &eh,
		KT_ELF_SHT_DYNSYM, entry_spec, vaddr_out);
	if (rc != 0)
		rc = search_sym_section(fp, info->file_base_off, &eh,
			KT_ELF_SHT_SYMTAB, entry_spec, vaddr_out);
	if (rc != 0)
		rc = search_dynamic_sym(fp, info->file_base_off, phdrs, eh.e_phnum,
			dt_symtab, dt_syment, dt_strtab, dt_strsz,
			dt_hash, dt_gnu_hash, entry_spec, vaddr_out);
	fclose(fp);

	if (rc == 0)
		return 0;
	if (is_all_hex(entry_spec)) {
		*vaddr_out = strtoull(entry_spec, NULL, 16);
		return 0;
	}
	return -ENOENT;
}

int kt_force_stop_pkg(const char *pkg) {
	char cmd[320];

	if (!kt_valid_pkg_name(pkg))
		return -EINVAL;
	snprintf(cmd, sizeof(cmd), "am force-stop %s >/dev/null 2>&1", pkg);
	return system(cmd) == 0 ? 0 : -EIO;
}

int kt_launch_pkg(const char *pkg) {
	char cmd[384];

	if (!kt_valid_pkg_name(pkg))
		return -EINVAL;
	snprintf(cmd, sizeof(cmd),
		"monkey -p %s -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1 &",
		pkg);
	return system(cmd) == 0 ? 0 : -EIO;
}

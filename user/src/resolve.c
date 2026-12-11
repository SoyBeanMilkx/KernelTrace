#include "resolve.h"

#include <ctype.h>
#include <dirent.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

#if defined(__linux__) || defined(__ANDROID__)
#include <sys/syscall.h>
#endif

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

static int read_sysfs_u64(const char *path, uint64_t *out) {
	FILE *fp = fopen(path, "r");
	unsigned long long v = 0;
	int ok;

	if (!fp)
		return -errno;
	ok = fscanf(fp, "%llu", &v) == 1;
	fclose(fp);
	if (!ok)
		return -EINVAL;
	*out = (uint64_t)v;
	return 0;
}

int kt_detect_cpu_topo(struct kt_cpu_topo *out) {
	uint64_t freqs[KT_MAX_SYS_CPUS];
	uint64_t min_freq = 0;
	uint64_t max_freq = 0;
	uint32_t count = 0;
	uint32_t i;

	if (!out)
		return -EINVAL;
	memset(out, 0, sizeof(*out));
	memset(freqs, 0, sizeof(freqs));

	for (i = 0; i < KT_MAX_SYS_CPUS; i++) {
		char path[128];
		uint64_t online = 1;
		uint64_t freq = 0;

		if (i > 0) {
			snprintf(path, sizeof(path),
				"/sys/devices/system/cpu/cpu%u/online", i);
			if (read_sysfs_u64(path, &online) == 0 && online == 0)
				continue;
		}
		snprintf(path, sizeof(path),
			"/sys/devices/system/cpu/cpu%u/cpufreq/cpuinfo_max_freq", i);
		if (read_sysfs_u64(path, &freq) != 0 || freq == 0)
			continue;
		freqs[i] = freq;
		count++;
		if (min_freq == 0 || freq < min_freq)
			min_freq = freq;
		if (freq > max_freq)
			max_freq = freq;
	}

	out->cpu_count = count;
	if (count < 2u || min_freq == 0 || max_freq <= min_freq)
		return -ENOENT;

	for (i = 0; i < KT_MAX_SYS_CPUS; i++) {
		if (!freqs[i])
			continue;
		if (freqs[i] == min_freq)
			out->little_mask |= (1ULL << i);
		else
			out->big_mask |= (1ULL << i);
	}
	return (out->little_mask && out->big_mask) ? 0 : -ENOENT;
}

int kt_pin_tid_mask(int32_t tid, uint64_t mask) {
#if (defined(__linux__) || defined(__ANDROID__)) && defined(SYS_sched_setaffinity)
	unsigned long set = (unsigned long)mask;

	if (!mask)
		return -EINVAL;
	if (syscall(SYS_sched_setaffinity, (long)tid, (long)sizeof(set), &set) != 0)
		return -errno;
	return 0;
#else
	(void)tid;
	(void)mask;
	return -ENOSYS;
#endif
}

int kt_pin_pid_threads_mask(int32_t pid, uint64_t mask) {
	char dir_path[64];
	DIR *dir;
	struct dirent *ent;
	int pinned = 0;

	if (pid <= 0 || !mask)
		return -EINVAL;

	snprintf(dir_path, sizeof(dir_path), "/proc/%d/task", pid);
	dir = opendir(dir_path);
	if (!dir)
		return kt_pin_tid_mask(pid, mask);

	while ((ent = readdir(dir)) != NULL) {
		char *endp = NULL;
		long tid;

		if (ent->d_name[0] < '0' || ent->d_name[0] > '9')
			continue;
		tid = strtol(ent->d_name, &endp, 10);
		if (!endp || *endp != '\0' || tid <= 0)
			continue;
		if (kt_pin_tid_mask((int32_t)tid, mask) == 0)
			pinned++;
	}
	closedir(dir);
	return pinned > 0 ? 0 : kt_pin_tid_mask(pid, mask);
}

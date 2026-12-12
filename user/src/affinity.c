#include "affinity.h"

#include <dirent.h>
#include <errno.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#if defined(__linux__) || defined(__ANDROID__)
#include <sys/syscall.h>
#endif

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

static int read_mask(int32_t tid, uint64_t *mask) {
#if defined(SYS_sched_getaffinity)
	*mask = 0;
	return syscall(SYS_sched_getaffinity, tid, sizeof(*mask), mask) < 0 ? -errno : 0;
#else
	(void)tid;
	(void)mask;
	return -ENOSYS;
#endif
}

static int set_mask(int32_t tid, uint64_t mask) {
#if defined(SYS_sched_setaffinity)
	return syscall(SYS_sched_setaffinity, tid, sizeof(mask), &mask) < 0 ? -errno : 0;
#else
	(void)tid;
	(void)mask;
	return -ENOSYS;
#endif
}

static int task_inode(int32_t pid, int32_t tid, ino_t *inode) {
	char path[64];
	struct stat st;

	snprintf(path, sizeof(path), "/proc/%d/task/%d", pid, tid);
	if (stat(path, &st) != 0)
		return -errno;
	*inode = st.st_ino;
	return 0;
}

int kt_affinity_apply(struct kt_affinity *state, int32_t pid, uint64_t mask) {
	char path[64];
	struct dirent *ent;
	DIR *dir;
	size_t capacity = 0;
	int error = 0;

	snprintf(path, sizeof(path), "/proc/%d/task", pid);
	dir = opendir(path);
	if (!dir)
		return -errno;
	state->pid = pid;
	while ((ent = readdir(dir))) {
		struct kt_saved_mask entry = {0};
		char *end;
		long tid = strtol(ent->d_name, &end, 10);
		int rc;

		if (*end || tid <= 0 || tid > INT32_MAX)
			continue;
		entry.tid = (int32_t)tid;
		rc = task_inode(pid, entry.tid, &entry.inode);
		if (!rc)
			rc = read_mask(entry.tid, &entry.original);
		if (rc) {
			if (rc != -ESRCH && rc != -ENOENT)
				error = rc;
			continue;
		}
		if (entry.original == mask)
			continue;
		if (state->count == capacity) {
			capacity = capacity ? capacity * 2 : 16;
			struct kt_saved_mask *next = realloc(state->saved, capacity * sizeof(*next));
			if (!next) {
				error = -ENOMEM;
				break;
			}
			state->saved = next;
		}
		rc = set_mask(entry.tid, mask);
		if (!rc) {
			if (read_mask(entry.tid, &entry.applied))
				entry.applied = mask;
			state->saved[state->count++] = entry;
		} else if (rc != -ESRCH) {
			error = rc;
		}
	}
	closedir(dir);
	return error;
}

int kt_affinity_restore(struct kt_affinity *state) {
	int error = 0;

	for (size_t i = 0; i < state->count; i++) {
		struct kt_saved_mask *entry = &state->saved[i];
		uint64_t current;
		ino_t inode;
		int rc = task_inode(state->pid, entry->tid, &inode);

		if (!rc && inode != entry->inode)
			continue;
		if (!rc)
			rc = read_mask(entry->tid, &current);
		if (!rc && current == entry->applied)
			rc = set_mask(entry->tid, entry->original);
		if (rc && rc != -ESRCH && rc != -ENOENT)
			error = rc;
	}
	free(state->saved);
	*state = (struct kt_affinity){0};
	return error;
}

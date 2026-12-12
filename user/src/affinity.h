#ifndef KTRACE_AFFINITY_H
#define KTRACE_AFFINITY_H

#include <stdint.h>
#include <sys/types.h>

#define KT_MAX_SYS_CPUS 64u

struct kt_cpu_topo {
	uint32_t cpu_count;
	uint64_t little_mask;
	uint64_t big_mask;
};

struct kt_saved_mask {
	int32_t tid;
	ino_t inode;
	uint64_t original;
	uint64_t applied;
};

struct kt_affinity {
	int32_t pid;
	size_t count;
	struct kt_saved_mask *saved;
};

int kt_detect_cpu_topo(struct kt_cpu_topo *out);
int kt_affinity_apply(struct kt_affinity *state, int32_t pid, uint64_t mask);
int kt_affinity_restore(struct kt_affinity *state);

#endif

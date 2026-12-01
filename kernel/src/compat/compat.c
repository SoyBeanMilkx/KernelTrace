#include "compat.h"

#include <common.h>
#include <kallsyms.h>
#include <kputils.h>
#include <linux/err.h>
#include <linux/errno.h>
#include <linux/sched.h>
#include <linux/string.h>
#include <log.h>

#define KT_MAX_CPU_MAP 12u
#define KT_PIDTYPE_PID 0
#define KT_PIDTYPE_TGID 1

static struct kt_compat_ctx g_compat;
static uint64_t g_cpu_mpidr_map[KT_MAX_CPU_MAP];

static void *lookup_pair(const char *first, const char *second) {
	void *addr = (void *)kallsyms_lookup_name(first);

	if (!addr)
		addr = (void *)kallsyms_lookup_name(second);
	return addr;
}

static int resolve_symbols(void) {
	g_compat.syms.single_step_handler =
		(void *)kallsyms_lookup_name("single_step_handler");
	g_compat.syms.breakpoint_handler =
		(void *)kallsyms_lookup_name("breakpoint_handler");
	g_compat.syms.switch_to =
		(void *)kallsyms_lookup_name("__switch_to");
	g_compat.syms.schedule_tail =
		(void *)kallsyms_lookup_name("schedule_tail");
	g_compat.syms.user_enable_single_step =
		(kt_single_step_fn_t)kallsyms_lookup_name("user_enable_single_step");
	g_compat.syms.user_disable_single_step =
		(kt_single_step_fn_t)kallsyms_lookup_name("user_disable_single_step");
	g_compat.syms.copy_from_user_nofault =
		(kt_copy_from_user_nofault_fn_t)lookup_pair(
			"copy_from_user_nofault", "probe_user_read");
	g_compat.syms.task_pid_nr_ns =
		(kt_task_pid_nr_ns_fn_t)kallsyms_lookup_name("__task_pid_nr_ns");
	g_compat.syms.vzalloc =
		(kt_vzalloc_fn_t)lookup_pair("vzalloc", "vzalloc_noprof");
	g_compat.syms.vfree =
		(kt_vfree_fn_t)kallsyms_lookup_name("vfree");
	g_compat.syms.memdup_user =
		(kt_memdup_user_fn_t)kallsyms_lookup_name("memdup_user");
	g_compat.syms.kvfree =
		(kt_kvfree_fn_t)kallsyms_lookup_name("kvfree");
	g_compat.syms.raw_spin_lock_irqsave =
		(kt_spin_lock_irqsave_fn_t)kallsyms_lookup_name("_raw_spin_lock_irqsave");
	g_compat.syms.raw_spin_unlock_irqrestore =
		(kt_spin_unlock_irqrestore_fn_t)kallsyms_lookup_name("_raw_spin_unlock_irqrestore");
	g_compat.syms.synchronize_rcu =
		(kt_synchronize_rcu_fn_t)kallsyms_lookup_name("synchronize_rcu");
	g_compat.syms.fget =
		(kt_fget_fn_t)kallsyms_lookup_name("fget");
	g_compat.syms.fput =
		(kt_fput_fn_t)kallsyms_lookup_name("fput");
	g_compat.syms.file_path =
		(kt_file_path_fn_t)kallsyms_lookup_name("file_path");
	g_compat.syms.d_path =
		(kt_d_path_fn_t)kallsyms_lookup_name("d_path");

	if (!g_compat.syms.single_step_handler ||
	    !g_compat.syms.breakpoint_handler ||
	    !g_compat.syms.switch_to ||
	    !g_compat.syms.user_enable_single_step ||
	    !g_compat.syms.user_disable_single_step ||
	    !g_compat.syms.vzalloc ||
	    !g_compat.syms.vfree ||
	    !g_compat.syms.memdup_user ||
	    !g_compat.syms.kvfree ||
	    !g_compat.syms.raw_spin_lock_irqsave ||
	    !g_compat.syms.raw_spin_unlock_irqrestore) {
		loge("missing required kernel symbols\n");
		return -ENOENT;
	}
	return 0;
}

int compat_init(void) {
	memset(&g_compat, 0, sizeof(g_compat));
	memset(g_cpu_mpidr_map, 0, sizeof(g_cpu_mpidr_map));

	g_compat.kernel_version = kver;
	g_compat.pid_offset = task_struct_offset.pid_offset;
	g_compat.tgid_offset = task_struct_offset.tgid_offset;
	g_compat.file_fpath_offset = -1;

	if (compat_btf_init(&g_compat.btf) == 0) {
		if (g_compat.pid_offset < 0)
			compat_btf_field_offset(&g_compat.btf, "task_struct", "pid",
				&g_compat.pid_offset);
		if (g_compat.tgid_offset < 0)
			compat_btf_field_offset(&g_compat.btf, "task_struct", "tgid",
				&g_compat.tgid_offset);
		compat_btf_field_offset(&g_compat.btf, "file", "f_path",
			&g_compat.file_fpath_offset);
	}

	int rc = resolve_symbols();
	if (rc)
		return rc;

	if ((g_compat.pid_offset < 0 || g_compat.tgid_offset < 0) &&
	    !g_compat.syms.task_pid_nr_ns) {
		loge("unable to resolve task pid/tgid access\n");
		return -ENOENT;
	}

	g_compat.ready = 1;
	logi("compat ready kver=0x%x pid_off=%d tgid_off=%d btf=%d\n",
		g_compat.kernel_version, g_compat.pid_offset,
		g_compat.tgid_offset, g_compat.btf.ready);
	return 0;
}

void compat_exit(void) {
	g_compat.ready = 0;
	compat_btf_exit(&g_compat.btf);
}

const struct kt_compat_ctx *compat_get(void) {
	return &g_compat;
}

int32_t compat_task_pid(const struct task_struct *task) {
	if (!task)
		return -1;
	if (g_compat.pid_offset >= 0)
		return *(const int32_t *)((const uint8_t *)task + g_compat.pid_offset);
	if (g_compat.syms.task_pid_nr_ns)
		return g_compat.syms.task_pid_nr_ns((struct task_struct *)task,
			KT_PIDTYPE_PID, 0);
	return -1;
}

int32_t compat_task_tgid(const struct task_struct *task) {
	if (!task)
		return -1;
	if (g_compat.tgid_offset >= 0)
		return *(const int32_t *)((const uint8_t *)task + g_compat.tgid_offset);
	if (g_compat.syms.task_pid_nr_ns)
		return g_compat.syms.task_pid_nr_ns((struct task_struct *)task,
			KT_PIDTYPE_TGID, 0);
	return -1;
}

int compat_read_user_u32_nofault(uint64_t uaddr, uint32_t *out_val) {
	if (!out_val || !g_compat.syms.copy_from_user_nofault)
		return -ENOSYS;
	return (int)g_compat.syms.copy_from_user_nofault(out_val, (const void *)uaddr,
		sizeof(*out_val));
}

void compat_enable_single_step(struct task_struct *task) {
	if (task && g_compat.syms.user_enable_single_step)
		g_compat.syms.user_enable_single_step(task);
}

void compat_disable_single_step(struct task_struct *task) {
	if (task && g_compat.syms.user_disable_single_step)
		g_compat.syms.user_disable_single_step(task);
}

void *compat_vzalloc(unsigned long size) {
	if (!g_compat.syms.vzalloc || !size)
		return 0;
	return g_compat.syms.vzalloc(size);
}

void compat_vfree(const void *addr) {
	if (addr && g_compat.syms.vfree)
		g_compat.syms.vfree(addr);
}

void *compat_memdup_user(const void *src, size_t len) {
	if (!g_compat.syms.memdup_user || !src || !len)
		return 0;
	return g_compat.syms.memdup_user(src, len);
}

void compat_kvfree(const void *addr) {
	if (addr && g_compat.syms.kvfree)
		g_compat.syms.kvfree(addr);
}

int compat_copy_to_user_bytes(void *dst, const void *src, int len) {
	return compat_copy_to_user(dst, src, len);
}

void compat_spin_init(struct kt_spinlock *lock) {
	if (lock)
		memset(lock, 0, sizeof(*lock));
}

unsigned long compat_spin_lock_irqsave(struct kt_spinlock *lock) {
	return g_compat.syms.raw_spin_lock_irqsave(lock->storage);
}

void compat_spin_unlock_irqrestore(struct kt_spinlock *lock, unsigned long flags) {
	g_compat.syms.raw_spin_unlock_irqrestore(lock->storage, flags);
}

uint16_t compat_cpu_id(void) {
	uint64_t mpidr;
	uint16_t i;

	asm volatile("mrs %0, mpidr_el1" : "=r"(mpidr));
	uint64_t key = (mpidr & 0x00ffffffULL) | (1ULL << 63);

	for (i = 0; i < KT_MAX_CPU_MAP; i++) {
		uint64_t cur = __atomic_load_n(&g_cpu_mpidr_map[i], __ATOMIC_ACQUIRE);
		if (cur == key)
			return i;
		if (cur == 0) {
			uint64_t expected = 0;
			if (__atomic_compare_exchange_n(&g_cpu_mpidr_map[i], &expected, key,
				0, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE))
				return i;
			if (expected == key)
				return i;
		}
	}
	return (uint16_t)((mpidr ^ (mpidr >> 8)) & (KT_MAX_CPU_MAP - 1u));
}

uint64_t compat_timestamp(void) {
	uint64_t cnt;

	asm volatile("mrs %0, cntvct_el0" : "=r"(cnt));
	return cnt;
}

void compat_sync_rcu(void) {
	if (g_compat.syms.synchronize_rcu)
		g_compat.syms.synchronize_rcu();
}

int compat_fd_basename(int32_t fd, char *out, size_t out_size) {
	struct file *filp;
	char path_buf[512];
	char *p = 0;
	const char *base;
	const char *s;
	size_t len;

	if (fd < 0 || !out || out_size < 2u)
		return -EINVAL;
	if (!g_compat.syms.fget || !g_compat.syms.fput)
		return -ENOSYS;

	filp = g_compat.syms.fget((unsigned int)fd);
	if (!filp)
		return -EBADF;

	if (g_compat.syms.file_path) {
		p = g_compat.syms.file_path(filp, path_buf, (int)sizeof(path_buf));
	} else if (g_compat.syms.d_path && g_compat.file_fpath_offset >= 0) {
		const struct path *fp = (const struct path *)((const uint8_t *)filp +
			g_compat.file_fpath_offset);
		p = g_compat.syms.d_path(fp, path_buf, (int)sizeof(path_buf));
	}

	g_compat.syms.fput(filp);

	if (!p || IS_ERR(p))
		return -ENOENT;

	base = p;
	for (s = p; *s; s++) {
		if (*s == '/')
			base = s + 1;
	}

	len = strlen(base);
	if (len >= out_size)
		len = out_size - 1u;
	memcpy(out, base, len);
	out[len] = '\0';
	return 0;
}

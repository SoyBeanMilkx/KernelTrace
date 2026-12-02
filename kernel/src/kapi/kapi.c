#include "kapi.h"

#include <common.h>
#include <kallsyms.h>
#include <kputils.h>
#include <linux/err.h>
#include <linux/errno.h>
#include <linux/sched.h>
#include <linux/string.h>
#include <log.h>

static struct kt_kapi_ctx g_kapi;
static uint64_t g_cpu_mpidr_map[KT_MAX_CPU_MAP];

static void *lookup_pair(const char *first, const char *second) {
	void *addr = (void *)kallsyms_lookup_name(first);

	if (!addr)
		addr = (void *)kallsyms_lookup_name(second);
	return addr;
}

static int resolve_symbols(void) {
	g_kapi.syms.single_step_handler =
		(void *)kallsyms_lookup_name("single_step_handler");
	g_kapi.syms.breakpoint_handler =
		(void *)kallsyms_lookup_name("breakpoint_handler");
	g_kapi.syms.switch_to =
		(void *)kallsyms_lookup_name("__switch_to");
	g_kapi.syms.schedule_tail =
		(void *)kallsyms_lookup_name("schedule_tail");
	g_kapi.syms.user_enable_single_step =
		(kt_single_step_fn_t)kallsyms_lookup_name("user_enable_single_step");
	g_kapi.syms.user_disable_single_step =
		(kt_single_step_fn_t)kallsyms_lookup_name("user_disable_single_step");
	g_kapi.syms.copy_from_user_nofault =
		(kt_copy_from_user_nofault_fn_t)lookup_pair(
			"copy_from_user_nofault", "probe_user_read");
	g_kapi.syms.task_pid_nr_ns =
		(kt_task_pid_nr_ns_fn_t)kallsyms_lookup_name("__task_pid_nr_ns");
	g_kapi.syms.vzalloc =
		(kt_vzalloc_fn_t)lookup_pair("vzalloc", "vzalloc_noprof");
	g_kapi.syms.vfree =
		(kt_vfree_fn_t)kallsyms_lookup_name("vfree");
	g_kapi.syms.memdup_user =
		(kt_memdup_user_fn_t)kallsyms_lookup_name("memdup_user");
	g_kapi.syms.kvfree =
		(kt_kvfree_fn_t)kallsyms_lookup_name("kvfree");
	g_kapi.syms.raw_spin_lock_irqsave =
		(kt_spin_lock_irqsave_fn_t)kallsyms_lookup_name("_raw_spin_lock_irqsave");
	g_kapi.syms.raw_spin_unlock_irqrestore =
		(kt_spin_unlock_irqrestore_fn_t)kallsyms_lookup_name("_raw_spin_unlock_irqrestore");
	g_kapi.syms.synchronize_rcu =
		(kt_synchronize_rcu_fn_t)kallsyms_lookup_name("synchronize_rcu");
	g_kapi.syms.fget =
		(kt_fget_fn_t)kallsyms_lookup_name("fget");
	g_kapi.syms.fput =
		(kt_fput_fn_t)kallsyms_lookup_name("fput");
	g_kapi.syms.file_path =
		(kt_file_path_fn_t)kallsyms_lookup_name("file_path");
	g_kapi.syms.d_path =
		(kt_d_path_fn_t)kallsyms_lookup_name("d_path");
	g_kapi.syms.on_each_cpu =
		(kt_on_each_cpu_fn_t)kallsyms_lookup_name("on_each_cpu");
	g_kapi.syms.smp_call_function =
		(kt_on_each_cpu_fn_t)kallsyms_lookup_name("smp_call_function");

	if (!g_kapi.syms.single_step_handler ||
	    !g_kapi.syms.breakpoint_handler ||
	    !g_kapi.syms.switch_to ||
	    !g_kapi.syms.user_enable_single_step ||
	    !g_kapi.syms.user_disable_single_step ||
	    !g_kapi.syms.vzalloc ||
	    !g_kapi.syms.vfree ||
	    !g_kapi.syms.memdup_user ||
	    !g_kapi.syms.kvfree ||
	    !g_kapi.syms.raw_spin_lock_irqsave ||
	    !g_kapi.syms.raw_spin_unlock_irqrestore) {
		loge("missing required kernel symbols\n");
		return -ENOENT;
	}
	return 0;
}

#ifdef KTRACE_BENCH_CODEGEN
static void register_bench_cpu(void *unused) {
	(void)unused;
	kapi_cpu_id();
}

/* Establish the same ring and lookup index after each manual module reload. */
static void seed_bench_cpu_map(void) {
	kapi_on_each_cpu(register_bench_cpu, 0);
	for (unsigned int i = 1; i < KT_MAX_CPU_MAP && g_cpu_mpidr_map[i]; i++) {
		uint64_t key = g_cpu_mpidr_map[i];
		unsigned int j = i;
		while (j && g_cpu_mpidr_map[j - 1] > key) {
			g_cpu_mpidr_map[j] = g_cpu_mpidr_map[j - 1];
			j--;
		}
		g_cpu_mpidr_map[j] = key;
	}
}
#endif

int kapi_init(void) {
	memset(&g_kapi, 0, sizeof(g_kapi));
	memset(g_cpu_mpidr_map, 0, sizeof(g_cpu_mpidr_map));

	g_kapi.kernel_version = kver;
	g_kapi.pid_offset = task_struct_offset.pid_offset;
	g_kapi.tgid_offset = task_struct_offset.tgid_offset;
	g_kapi.file_fpath_offset = -1;

	if (kapi_btf_init(&g_kapi.btf) == 0) {
		if (g_kapi.pid_offset < 0)
			kapi_btf_field_offset(&g_kapi.btf, "task_struct", "pid",
				&g_kapi.pid_offset);
		if (g_kapi.tgid_offset < 0)
			kapi_btf_field_offset(&g_kapi.btf, "task_struct", "tgid",
				&g_kapi.tgid_offset);
		kapi_btf_field_offset(&g_kapi.btf, "file", "f_path",
			&g_kapi.file_fpath_offset);
	}

	int rc = resolve_symbols();
	if (rc)
		return rc;

	if ((g_kapi.pid_offset < 0 || g_kapi.tgid_offset < 0) &&
	    !g_kapi.syms.task_pid_nr_ns) {
		loge("unable to resolve task pid/tgid access\n");
		return -ENOENT;
	}

	g_kapi.ready = 1;
#ifdef KTRACE_BENCH_CODEGEN
	seed_bench_cpu_map();
#endif
	logi("kapi ready kver=0x%x pid_off=%d tgid_off=%d btf=%d\n",
		g_kapi.kernel_version, g_kapi.pid_offset,
		g_kapi.tgid_offset, g_kapi.btf.ready);
	return 0;
}

void kapi_exit(void) {
	g_kapi.ready = 0;
	kapi_btf_exit(&g_kapi.btf);
}

const struct kt_kapi_ctx *kapi_get(void) {
	return &g_kapi;
}

int32_t kapi_task_pid(const struct task_struct *task) {
	if (!task)
		return -1;
	if (g_kapi.pid_offset >= 0)
		return *(const int32_t *)((const uint8_t *)task + g_kapi.pid_offset);
	if (g_kapi.syms.task_pid_nr_ns)
		return g_kapi.syms.task_pid_nr_ns((struct task_struct *)task,
			KT_PIDTYPE_PID, 0);
	return -1;
}

int32_t kapi_task_tgid(const struct task_struct *task) {
	if (!task)
		return -1;
	if (g_kapi.tgid_offset >= 0)
		return *(const int32_t *)((const uint8_t *)task + g_kapi.tgid_offset);
	if (g_kapi.syms.task_pid_nr_ns)
		return g_kapi.syms.task_pid_nr_ns((struct task_struct *)task,
			KT_PIDTYPE_TGID, 0);
	return -1;
}

int kapi_read_user_u32_nofault(uint64_t uaddr, uint32_t *out_val) {
	if (!out_val || !g_kapi.syms.copy_from_user_nofault)
		return -ENOSYS;
	return (int)g_kapi.syms.copy_from_user_nofault(out_val, (const void *)uaddr,
		sizeof(*out_val));
}

void kapi_enable_single_step(struct task_struct *task) {
	if (task && g_kapi.syms.user_enable_single_step)
		g_kapi.syms.user_enable_single_step(task);
}

void kapi_disable_single_step(struct task_struct *task) {
	if (task && g_kapi.syms.user_disable_single_step)
		g_kapi.syms.user_disable_single_step(task);
}

void *kapi_vzalloc(unsigned long size) {
	if (!g_kapi.syms.vzalloc || !size)
		return 0;
	return g_kapi.syms.vzalloc(size);
}

void kapi_vfree(const void *addr) {
	if (addr && g_kapi.syms.vfree)
		g_kapi.syms.vfree(addr);
}

void *kapi_memdup_user(const void *src, size_t len) {
	if (!g_kapi.syms.memdup_user || !src || !len)
		return 0;
	return g_kapi.syms.memdup_user(src, len);
}

void kapi_kvfree(const void *addr) {
	if (addr && g_kapi.syms.kvfree)
		g_kapi.syms.kvfree(addr);
}

int kapi_copy_from_user_bytes(void *dst, const void *src, size_t len) {
	void *tmp;

	if (!dst || !src || !len)
		return -EINVAL;
	if (g_kapi.syms.copy_from_user_nofault &&
	    g_kapi.syms.copy_from_user_nofault(dst, src, len) == 0)
		return 0;
	tmp = kapi_memdup_user(src, len);
	if (!tmp || IS_ERR(tmp))
		return tmp ? (int)PTR_ERR(tmp) : -EFAULT;
	memcpy(dst, tmp, len);
	memset(tmp, 0, len);
	kapi_kvfree(tmp);
	return 0;
}

int kapi_copy_to_user_bytes(void *dst, const void *src, int len) {
	return compat_copy_to_user(dst, src, len);
}

void kapi_spin_init(struct kt_spinlock *lock) {
	if (lock)
		memset(lock, 0, sizeof(*lock));
}

unsigned long kapi_spin_lock_irqsave(struct kt_spinlock *lock) {
	return g_kapi.syms.raw_spin_lock_irqsave(lock->storage);
}

void kapi_spin_unlock_irqrestore(struct kt_spinlock *lock, unsigned long flags) {
	g_kapi.syms.raw_spin_unlock_irqrestore(lock->storage, flags);
}

uint16_t kapi_cpu_id(void) {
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

uint64_t kapi_timestamp(void) {
	uint64_t cnt;

	asm volatile("mrs %0, cntvct_el0" : "=r"(cnt));
	return cnt;
}

void kapi_sync_rcu(void) {
	if (g_kapi.syms.synchronize_rcu)
		g_kapi.syms.synchronize_rcu();
}

void kapi_on_each_cpu(kt_smp_call_fn_t fn, void *info) {
	uint64_t flags;

	if (!fn)
		return;
	if (g_kapi.syms.on_each_cpu) {
		g_kapi.syms.on_each_cpu(fn, info, 1);
		return;
	}
	if (g_kapi.syms.smp_call_function)
		g_kapi.syms.smp_call_function(fn, info, 1);
	flags = kapi_irq_save();
	fn(info);
	kapi_irq_restore(flags);
}

int kapi_fd_basename(int32_t fd, char *out, size_t out_size) {
	struct file *filp;
	char path_buf[512];
	char *p = 0;
	const char *base;
	const char *s;
	size_t len;

	if (fd < 0 || !out || out_size < 2u)
		return -EINVAL;
	if (!g_kapi.syms.fget || !g_kapi.syms.fput)
		return -ENOSYS;

	filp = g_kapi.syms.fget((unsigned int)fd);
	if (!filp)
		return -EBADF;

	if (g_kapi.syms.file_path) {
		p = g_kapi.syms.file_path(filp, path_buf, (int)sizeof(path_buf));
	} else if (g_kapi.syms.d_path && g_kapi.file_fpath_offset >= 0) {
		const struct path *fp = (const struct path *)((const uint8_t *)filp +
			g_kapi.file_fpath_offset);
		p = g_kapi.syms.d_path(fp, path_buf, (int)sizeof(path_buf));
	}

	g_kapi.syms.fput(filp);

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

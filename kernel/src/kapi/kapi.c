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
static uint8_t g_mpidr_fast[KT_MPIDR_FAST_SIZE];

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
	g_kapi.syms.task_work_add =
		(kt_task_work_add_fn_t)kallsyms_lookup_name("task_work_add");
	g_kapi.syms.msleep =
		(kt_msleep_fn_t)kallsyms_lookup_name("msleep");

	if (!g_kapi.syms.single_step_handler ||
	    !g_kapi.syms.breakpoint_handler ||
	    !g_kapi.syms.switch_to ||
	    !g_kapi.syms.user_enable_single_step ||
	    !g_kapi.syms.user_disable_single_step ||
	    !g_kapi.syms.vzalloc ||
	    !g_kapi.syms.vfree ||
	    !g_kapi.syms.memdup_user ||
	    !g_kapi.syms.kvfree) {
		loge("missing required kernel symbols\n");
		return -ENOENT;
	}
	return 0;
}

int kapi_init(void) {
	memset(&g_kapi, 0, sizeof(g_kapi));
	memset(g_cpu_mpidr_map, 0, sizeof(g_cpu_mpidr_map));
	memset(g_mpidr_fast, 0xff, sizeof(g_mpidr_fast));

	g_kapi.kernel_version = kver;
	g_kapi.pid_offset = task_struct_offset.pid_offset;
	g_kapi.tgid_offset = task_struct_offset.tgid_offset;
	g_kapi.file_fpath_offset = -1;
	g_kapi.ti_flags_offset = 0;
	g_kapi.fpsimd_offset = -1;

	if (kapi_btf_init(&g_kapi.btf) == 0) {
		static const char *const fp_uw_path[] = {
			"thread", "uw", "fpsimd_state", "vregs"
		};
		static const char *const fp_flat_path[] = {
			"thread", "fpsimd_state", "vregs"
		};

		if (g_kapi.pid_offset < 0)
			kapi_btf_field_offset(&g_kapi.btf, "task_struct", "pid",
				&g_kapi.pid_offset);
		if (g_kapi.tgid_offset < 0)
			kapi_btf_field_offset(&g_kapi.btf, "task_struct", "tgid",
				&g_kapi.tgid_offset);
		kapi_btf_field_offset(&g_kapi.btf, "file", "f_path",
			&g_kapi.file_fpath_offset);
		kapi_btf_field_offset(&g_kapi.btf, "thread_info", "flags",
			&g_kapi.ti_flags_offset);
		if (kapi_btf_field_path(&g_kapi.btf, "task_struct",
			fp_uw_path, 4u, &g_kapi.fpsimd_offset) != 0)
			kapi_btf_field_path(&g_kapi.btf, "task_struct",
				fp_flat_path, 3u, &g_kapi.fpsimd_offset);
	}

	int rc = resolve_symbols();
	if (rc)
		return rc;

	if ((g_kapi.pid_offset < 0 || g_kapi.tgid_offset < 0) &&
	    !g_kapi.syms.task_pid_nr_ns) {
		loge("unable to resolve task pid/tgid access\n");
		return -ENOENT;
	}

	const uint32_t *nr_cpus_ptr = (const uint32_t *)kallsyms_lookup_name("nr_cpu_ids");
	uint32_t nr_cpus = nr_cpus_ptr ? *nr_cpus_ptr : KT_MAX_CPU_MAP;

	if (!nr_cpus || nr_cpus > KT_MAX_CPU_MAP)
		nr_cpus = KT_MAX_CPU_MAP;
	g_kapi.cpu_count = nr_cpus;

	g_kapi.ready = 1;
	logi("kapi ready kver=0x%x pid_off=%d tgid_off=%d fp_off=%d btf=%d cpus=%u bp=%d\n",
		g_kapi.kernel_version, g_kapi.pid_offset,
		g_kapi.tgid_offset, g_kapi.fpsimd_offset,
		g_kapi.btf.ready, g_kapi.cpu_count,
		kapi_can_sleep_bp());
	return 0;
}

void kapi_exit(void) {
	g_kapi.ready = 0;
	kapi_btf_exit(&g_kapi.btf);
}

const struct kt_kapi_ctx *kapi_get(void) {
	return &g_kapi;
}

uint32_t kapi_cpu_count(void) {
	return g_kapi.cpu_count ? g_kapi.cpu_count : KT_MAX_CPU_MAP;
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

static inline uint64_t untag_user_addr(uint64_t uaddr) {
	return (uaddr & (1ULL << 55)) ?
		(uaddr | 0xff00000000000000ULL) :
		(uaddr & 0x00ffffffffffffffULL);
}

int kapi_read_user_u32_nofault(uint64_t uaddr, uint32_t *out_val) {
	if (!out_val || !g_kapi.syms.copy_from_user_nofault)
		return -ENOSYS;
	return (int)g_kapi.syms.copy_from_user_nofault(out_val,
		(const void *)untag_user_addr(uaddr), sizeof(*out_val));
}

int kapi_read_user_u64_nofault(uint64_t uaddr, uint64_t *out_val) {
	if (!out_val || !g_kapi.syms.copy_from_user_nofault)
		return -ENOSYS;
	return (int)g_kapi.syms.copy_from_user_nofault(out_val,
		(const void *)untag_user_addr(uaddr), sizeof(*out_val));
}

int kapi_read_user_nofault(uint64_t uaddr, void *dst, size_t len) {
	if (!dst || !len)
		return -EINVAL;
	if (!g_kapi.syms.copy_from_user_nofault)
		return -ENOSYS;
	return (int)g_kapi.syms.copy_from_user_nofault(dst,
		(const void *)untag_user_addr(uaddr), len);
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

static void *kapi_memdup_user(const void *src, size_t len) {
	if (!g_kapi.syms.memdup_user || !src || !len)
		return 0;
	return g_kapi.syms.memdup_user(src, len);
}

static void kapi_kvfree(const void *addr) {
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
	__atomic_store_n(&lock->held, 0u, __ATOMIC_RELAXED);
}

unsigned long kapi_spin_lock_irqsave(struct kt_spinlock *lock) {
	unsigned long flags = kapi_irq_save();

	while (__atomic_exchange_n(&lock->held, 1u, __ATOMIC_ACQUIRE)) {
		while (__atomic_load_n(&lock->held, __ATOMIC_RELAXED))
			kapi_cpu_relax();
	}
	return flags;
}

void kapi_spin_unlock_irqrestore(struct kt_spinlock *lock, unsigned long flags) {
	__atomic_store_n(&lock->held, 0u, __ATOMIC_RELEASE);
	kapi_irq_restore(flags);
}

uint16_t kapi_cpu_id(void) {
	uint64_t mpidr;
	uint64_t aff;
	uint64_t key;
	uint16_t i;
	int fast_ok;
	uint8_t fast_idx = 0;

	asm volatile("mrs %0, mpidr_el1" : "=r"(mpidr));
	aff = mpidr & 0x00ffffffULL;
	fast_ok = (aff & 0x00fff0f0ULL) == 0;
	if (__builtin_expect(fast_ok, 1)) {
		uint8_t mapped;
		fast_idx = (uint8_t)((aff & 0x0fu) | ((aff >> 4) & 0xf0u));
		mapped = __atomic_load_n(&g_mpidr_fast[fast_idx], __ATOMIC_RELAXED);
		if (__builtin_expect(mapped < KT_MAX_CPU_MAP, 1))
			return mapped;
	}

	key = aff | (1ULL << 63);
	for (i = 0; i < KT_MAX_CPU_MAP; i++) {
		uint64_t cur = __atomic_load_n(&g_cpu_mpidr_map[i], __ATOMIC_ACQUIRE);
		if (cur == key) {
			if (fast_ok)
				__atomic_store_n(&g_mpidr_fast[fast_idx], (uint8_t)i, __ATOMIC_RELAXED);
			return i;
		}
		if (cur == 0) {
			uint64_t expected = 0;
			if (__atomic_compare_exchange_n(&g_cpu_mpidr_map[i], &expected, key,
				0, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE) || expected == key) {
				if (fast_ok)
					__atomic_store_n(&g_mpidr_fast[fast_idx], (uint8_t)i, __ATOMIC_RELAXED);
				return i;
			}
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

int kapi_can_sleep_bp(void) {
	return g_kapi.syms.task_work_add && g_kapi.syms.msleep;
}

int kapi_task_work_add_resume(struct task_struct *task, struct kt_callback_head *work) {
	if (!task || !work || !g_kapi.syms.task_work_add)
		return -ENOSYS;
	return g_kapi.syms.task_work_add(task, work, KT_TWA_RESUME);
}

void kapi_msleep(unsigned int ms) {
	if (g_kapi.syms.msleep)
		g_kapi.syms.msleep(ms);
}

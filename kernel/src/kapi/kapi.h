#ifndef KTRACE_KAPI_H
#define KTRACE_KAPI_H

#include <ktypes.h>

#include "btf.h"

#define KT_MAX_CPU_MAP 16u
#define KT_MPIDR_FAST_SIZE 256u
#define KT_PIDTYPE_PID 0
#define KT_PIDTYPE_TGID 1
#define KT_DAIF_IRQ_MASK (1ULL << 7)
#define KT_TWA_RESUME 1

struct task_struct;
struct pt_regs;
struct pid_namespace;
struct file;
struct path;
struct kt_callback_head;

typedef void (*kt_callback_fn_t)(struct kt_callback_head *head);

struct kt_callback_head {
	struct kt_callback_head *next;
	kt_callback_fn_t func;
};

_Static_assert(sizeof(struct kt_callback_head) == 16, "callback_head ABI");

typedef void (*kt_single_step_fn_t)(struct task_struct *task);
typedef long (*kt_copy_from_user_nofault_fn_t)(void *dst, const void *src, size_t size);
typedef int32_t (*kt_task_pid_nr_ns_fn_t)(struct task_struct *task, int type,
	struct pid_namespace *ns);
typedef void *(*kt_vzalloc_fn_t)(unsigned long size);
typedef void (*kt_vfree_fn_t)(const void *addr);
typedef void *(*kt_memdup_user_fn_t)(const void *src, size_t len);
typedef void (*kt_kvfree_fn_t)(const void *addr);
typedef void (*kt_synchronize_rcu_fn_t)(void);
typedef struct file *(*kt_fget_fn_t)(unsigned int fd);
typedef void (*kt_fput_fn_t)(struct file *file);
typedef char *(*kt_file_path_fn_t)(struct file *filp, char *buf, int buflen);
typedef char *(*kt_d_path_fn_t)(const struct path *path, char *buf, int buflen);
typedef void (*kt_smp_call_fn_t)(void *info);
typedef void (*kt_on_each_cpu_fn_t)(kt_smp_call_fn_t func, void *info, int wait);
typedef int (*kt_task_work_add_fn_t)(struct task_struct *task,
	struct kt_callback_head *work, int notify);
typedef void (*kt_msleep_fn_t)(unsigned int msecs);

struct kt_spinlock {
	uint32_t held;
};

struct kt_kapi_syms {
	void *single_step_handler;
	void *breakpoint_handler;
	void *switch_to;
	void *schedule_tail;
	kt_single_step_fn_t user_enable_single_step;
	kt_single_step_fn_t user_disable_single_step;
	kt_copy_from_user_nofault_fn_t copy_from_user_nofault;
	kt_task_pid_nr_ns_fn_t task_pid_nr_ns;
	kt_vzalloc_fn_t vzalloc;
	kt_vfree_fn_t vfree;
	kt_memdup_user_fn_t memdup_user;
	kt_kvfree_fn_t kvfree;
	kt_synchronize_rcu_fn_t synchronize_rcu;
	kt_fget_fn_t fget;
	kt_fput_fn_t fput;
	kt_file_path_fn_t file_path;
	kt_d_path_fn_t d_path;
	kt_on_each_cpu_fn_t on_each_cpu;
	kt_on_each_cpu_fn_t smp_call_function;
	kt_task_work_add_fn_t task_work_add;
	kt_msleep_fn_t msleep;
};

struct kt_kapi_ctx {
	uint32_t kernel_version;
	struct kt_btf_ctx btf;
	int32_t pid_offset;
	int32_t tgid_offset;
	int32_t file_fpath_offset;
	int32_t ti_flags_offset;
	int32_t fpsimd_offset;
	struct kt_kapi_syms syms;
	uint32_t cpu_count;
	int ready;
};

int kapi_init(void);
void kapi_exit(void);
const struct kt_kapi_ctx *kapi_get(void);
uint32_t kapi_cpu_count(void);

int32_t kapi_task_pid(const struct task_struct *task);
int32_t kapi_task_tgid(const struct task_struct *task);
int kapi_read_user_u32_nofault(uint64_t uaddr, uint32_t *out_val);
int kapi_read_user_u64_nofault(uint64_t uaddr, uint64_t *out_val);
int kapi_read_user_nofault(uint64_t uaddr, void *dst, size_t len);
void kapi_enable_single_step(struct task_struct *task);
void kapi_disable_single_step(struct task_struct *task);

void *kapi_vzalloc(unsigned long size);
void kapi_vfree(const void *addr);
int kapi_copy_from_user_bytes(void *dst, const void *src, size_t len);
int kapi_copy_to_user_bytes(void *dst, const void *src, int len);

static inline uint64_t kapi_irq_save(void) {
	uint64_t flags;

	asm volatile("mrs %0, daif\n\tmsr daifset, #2" : "=r"(flags) :: "memory");
	return flags;
}

static inline void kapi_irq_restore(uint64_t flags) {
	asm volatile("msr daif, %0" :: "r"(flags) : "memory");
}

static inline void kapi_cpu_relax(void) {
	asm volatile("yield" ::: "memory");
}

static inline uint64_t kapi_cntfrq(void) {
	uint64_t freq;

	asm volatile("mrs %0, cntfrq_el0" : "=r"(freq));
	return freq;
}

void kapi_spin_init(struct kt_spinlock *lock);
unsigned long kapi_spin_lock_irqsave(struct kt_spinlock *lock);
void kapi_spin_unlock_irqrestore(struct kt_spinlock *lock, unsigned long flags);

uint16_t kapi_cpu_id(void);
uint64_t kapi_timestamp(void);
void kapi_sync_rcu(void);
void kapi_on_each_cpu(kt_smp_call_fn_t fn, void *info);
int kapi_fd_basename(int32_t fd, char *out, size_t out_size);
int kapi_can_sleep_bp(void);
int kapi_task_work_add_resume(struct task_struct *task, struct kt_callback_head *work);
void kapi_msleep(unsigned int ms);

#endif

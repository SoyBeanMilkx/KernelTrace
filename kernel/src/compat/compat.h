#ifndef KTRACE_COMPAT_H
#define KTRACE_COMPAT_H

#include <ktypes.h>

#include "btf.h"

struct task_struct;
struct pt_regs;
struct pid_namespace;
struct file;
struct path;

typedef void (*kt_single_step_fn_t)(struct task_struct *task);
typedef long (*kt_copy_from_user_nofault_fn_t)(void *dst, const void *src, size_t size);
typedef int32_t (*kt_task_pid_nr_ns_fn_t)(struct task_struct *task, int type,
	struct pid_namespace *ns);
typedef void *(*kt_vzalloc_fn_t)(unsigned long size);
typedef void (*kt_vfree_fn_t)(const void *addr);
typedef void *(*kt_memdup_user_fn_t)(const void *src, size_t len);
typedef void (*kt_kvfree_fn_t)(const void *addr);
typedef unsigned long (*kt_spin_lock_irqsave_fn_t)(void *lock);
typedef void (*kt_spin_unlock_irqrestore_fn_t)(void *lock, unsigned long flags);
typedef void (*kt_synchronize_rcu_fn_t)(void);
typedef struct file *(*kt_fget_fn_t)(unsigned int fd);
typedef void (*kt_fput_fn_t)(struct file *file);
typedef char *(*kt_file_path_fn_t)(struct file *filp, char *buf, int buflen);
typedef char *(*kt_d_path_fn_t)(const struct path *path, char *buf, int buflen);

struct kt_spinlock {
	uint8_t storage[64];
};

struct kt_compat_syms {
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
	kt_spin_lock_irqsave_fn_t raw_spin_lock_irqsave;
	kt_spin_unlock_irqrestore_fn_t raw_spin_unlock_irqrestore;
	kt_synchronize_rcu_fn_t synchronize_rcu;
	kt_fget_fn_t fget;
	kt_fput_fn_t fput;
	kt_file_path_fn_t file_path;
	kt_d_path_fn_t d_path;
};

struct kt_compat_ctx {
	uint32_t kernel_version;
	struct kt_btf_ctx btf;
	int32_t pid_offset;
	int32_t tgid_offset;
	int32_t file_fpath_offset;
	struct kt_compat_syms syms;
	int ready;
};

int compat_init(void);
void compat_exit(void);
const struct kt_compat_ctx *compat_get(void);

int32_t compat_task_pid(const struct task_struct *task);
int32_t compat_task_tgid(const struct task_struct *task);
int compat_read_user_u32_nofault(uint64_t uaddr, uint32_t *out_val);
void compat_enable_single_step(struct task_struct *task);
void compat_disable_single_step(struct task_struct *task);

void *compat_vzalloc(unsigned long size);
void compat_vfree(const void *addr);
void *compat_memdup_user(const void *src, size_t len);
void compat_kvfree(const void *addr);
int compat_copy_to_user_bytes(void *dst, const void *src, int len);

void compat_spin_init(struct kt_spinlock *lock);
unsigned long compat_spin_lock_irqsave(struct kt_spinlock *lock);
void compat_spin_unlock_irqrestore(struct kt_spinlock *lock, unsigned long flags);

uint16_t compat_cpu_id(void);
uint64_t compat_timestamp(void);
void compat_sync_rcu(void);
int compat_fd_basename(int32_t fd, char *out, size_t out_size);

#endif

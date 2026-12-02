#ifndef KTRACE_HOOKS_H
#define KTRACE_HOOKS_H

#define KT_NR_MMAP 222
#define KT_HOOKS_CLOSED (1ULL << 63)
#define KT_HOOKS_RESETTING (1ULL << 62)

int hooks_install(void);
void hooks_uninstall(void);
int hooks_support_mmap(void);
int hooks_try_pause(void);
void hooks_resume(void);

#endif

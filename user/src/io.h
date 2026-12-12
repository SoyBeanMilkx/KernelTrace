#ifndef KTRACE_USER_IO_H
#define KTRACE_USER_IO_H

#include <sys/types.h>

const char *kt_path_basename(const char *path);
int kt_write_all(int fd, const void *data, size_t len);
int kt_pwrite_all(int fd, const void *data, size_t len, off_t pos);

#endif

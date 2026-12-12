#ifndef KTRACE_TEST_IO_FAULTS_H
#define KTRACE_TEST_IO_FAULTS_H

#include <stdio.h>
#include <unistd.h>

ssize_t test_write(int fd, const void *buf, size_t len);
ssize_t test_pwrite(int fd, const void *buf, size_t len, off_t pos);
int test_sync(int fd);
int test_close(int fd);
int test_rename(const char *src, const char *dst);

#define write test_write
#define pwrite test_pwrite
#define fsync test_sync
#define close test_close
#define rename test_rename

#endif

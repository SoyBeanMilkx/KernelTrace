#include "io.h"

#include <errno.h>
#include <stdint.h>
#include <string.h>
#include <unistd.h>

const char *kt_path_basename(const char *path) {
	const char *slash = strrchr(path, '/');

	return slash ? slash + 1 : path;
}

static int write_all(int fd, const uint8_t *buf, size_t len, off_t pos) {
	size_t off = 0;

	while (off < len) {
		ssize_t n = pos < 0 ? write(fd, buf + off, len - off) :
			pwrite(fd, buf + off, len - off, pos + (off_t)off);
		if (n < 0) {
			if (errno == EINTR)
				continue;
			return -errno;
		}
		if (n == 0)
			return -EIO;
		off += (size_t)n;
	}
	return 0;
}

int kt_write_all(int fd, const void *data, size_t len) {
	return write_all(fd, data, len, -1);
}

int kt_pwrite_all(int fd, const void *data, size_t len, off_t pos) {
	return pos < 0 ? -EINVAL : write_all(fd, data, len, pos);
}

#ifndef KTRACE_LOG_H
#define KTRACE_LOG_H

#include_next <log.h>

#define KTRACE_LOG_TAG "ktrace: "

#define logi(fmt, ...) logki(KTRACE_LOG_TAG fmt, ##__VA_ARGS__)
#define logw(fmt, ...) logkw(KTRACE_LOG_TAG fmt, ##__VA_ARGS__)
#define loge(fmt, ...) logke(KTRACE_LOG_TAG fmt, ##__VA_ARGS__)

#endif

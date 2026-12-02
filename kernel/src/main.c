#include <kpmodule.h>
#include <log.h>

#include "kapi/kapi.h"
#include "core/control.h"
#include "core/hwbp.h"
#include "core/ring.h"
#include "core/tracer.h"

static long ktrace_init(const char *args, const char *event, void *__user reserved) {
	int rc;

	(void)args;
	(void)event;
	(void)reserved;

	rc = kapi_init();
	if (rc) {
		loge("kapi_init failed: %d\n", rc);
		return rc;
	}

	rc = ring_init();
	if (rc)
		goto err_kapi;

	rc = hwbp_init();
	if (rc)
		goto err_ring;

	rc = tracer_init();
	if (rc)
		goto err_hwbp;

	rc = control_init();
	if (rc)
		goto err_tracer;

	control_start();
	logi("initialized\n");
	return 0;

err_tracer:
	tracer_exit();
err_hwbp:
	hwbp_exit();
err_ring:
	ring_exit();
err_kapi:
	kapi_exit();
	return rc;
}

static long ktrace_exit(void *__user reserved) {
	(void)reserved;

	control_exit();
	tracer_exit();
	hwbp_exit();
	ring_exit();
	kapi_exit();
	logi("exited\n");
	return 0;
}

KPM_NAME("ktrace");
#ifdef KTRACE_RELEASE_CANDIDATE
KPM_VERSION("0.1.0-release-b");
#elif defined(KTRACE_BENCH_IRQ_AB)
KPM_VERSION("0.1.0-irq-ab");
#elif defined(KTRACE_BENCH_REGS_AB)
KPM_VERSION("0.1.0-regs-ab");
#elif defined(KTRACE_BENCH_REGINPUT_AB)
KPM_VERSION("0.1.0-reginput-ab");
#elif defined(KTRACE_BENCH_CPUID_AB)
KPM_VERSION("0.1.0-cpuid-ab");
#elif defined(KTRACE_BENCH_STEPCOUNT_AB)
KPM_VERSION("0.1.0-stepcount-ab");
#elif defined(KTRACE_BENCH_HOOKCOUNT_AB)
KPM_VERSION("0.1.0-hookcount-ab");
#elif defined(KTRACE_BENCH_SLOTCACHE_AB)
KPM_VERSION("0.1.0-slotcache-ab");
#elif defined(KTRACE_BENCH_SLOTMETA_AB)
KPM_VERSION("0.1.0-slotmeta-ab");
#elif defined(KTRACE_BENCH_INSNCACHE_AB)
KPM_VERSION("0.1.0-insncache-ab");
#elif defined(KTRACE_BENCH_OUTERIRQ_AB)
KPM_VERSION("0.1.0-outerirq-ab");
#elif defined(KTRACE_BENCH_SCHED_AB)
KPM_VERSION("0.1.0-sched-ab");
#elif defined(KTRACE_BENCH_LAYOUT_AB)
KPM_VERSION("0.1.0-layout-ab");
#elif defined(KTRACE_BENCH_READCACHE_AB)
KPM_VERSION("0.1.0-readcache-ab");
#elif defined(KTRACE_BENCH_CODEGEN)
#ifdef __OPTIMIZE_SIZE__
KPM_VERSION("0.1.0-codegen-oz");
#else
KPM_VERSION("0.1.0-codegen-o2");
#endif
#else
KPM_VERSION("0.1.0");
#endif
KPM_LICENSE("GPL v2");
KPM_AUTHOR("yuuki");
KPM_DESCRIPTION("ARM64 kernel single-step instruction tracer");

KPM_INIT(ktrace_init);
KPM_CTL0(control_ctl0);
KPM_EXIT(ktrace_exit);

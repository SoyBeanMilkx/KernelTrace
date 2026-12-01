#include <kpmodule.h>
#include <log.h>

#include "compat/compat.h"
#include "core/control.h"
#include "core/hwbp.h"
#include "core/ring.h"
#include "core/tracer.h"

static long ktrace_init(const char *args, const char *event, void *__user reserved) {
	int rc;

	(void)args;
	(void)event;
	(void)reserved;

	rc = compat_init();
	if (rc) {
		loge("compat_init failed: %d\n", rc);
		return rc;
	}

	rc = ring_init();
	if (rc)
		goto err_compat;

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
err_compat:
	compat_exit();
	return rc;
}

static long ktrace_exit(void *__user reserved) {
	(void)reserved;

	control_exit();
	tracer_exit();
	hwbp_exit();
	ring_exit();
	compat_exit();
	logi("exited\n");
	return 0;
}

KPM_NAME("ktrace");
KPM_VERSION("0.1.0");
KPM_LICENSE("GPL v2");
KPM_AUTHOR("yuuki");
KPM_DESCRIPTION("ARM64 kernel single-step instruction tracer");

KPM_INIT(ktrace_init);
KPM_CTL0(control_ctl0);
KPM_EXIT(ktrace_exit);

#include "client.h"
#include "session.h"
#include "symbols.h"

#include <stdio.h>
#include <string.h>

static int cmd_sym_init(void) {
	char sym_dir[KT_KSYM_MAX_PATH];
	int rc;

	rc = kt_symbols_default_dir(sym_dir, sizeof(sym_dir));
	if (rc != 0) {
		fprintf(stderr, "resolve sym dir failed: %d\n", rc);
		return 1;
	}
	rc = kt_symbols_init_system(sym_dir);
	if (rc != 0) {
		fprintf(stderr, "sym-init failed: %d\n", rc);
		return 1;
	}
	return 0;
}

int main(int argc, char **argv) {
	if (argc < 2 || (argc != 2 && strcmp(argv[1], "trace"))) {
		kt_print_usage(argv[0]);
		return 1;
	}

	if (strcmp(argv[1], "ping") == 0) {
		int rc = kt_client_ping();
		if (rc != 0) {
			fprintf(stderr, "ping failed: %d\n", rc);
			return 1;
		}
		printf("pong\n");
		return 0;
	}

	if (strcmp(argv[1], "status") == 0) {
		struct ktrace_status_rsp rsp;
		int rc = kt_client_status(&rsp);
		if (rc != 0) {
			fprintf(stderr, "status failed: %d\n", rc);
			return 1;
		}
		kt_print_status(&rsp);
		return 0;
	}

	if (strcmp(argv[1], "stop") == 0) {
		int rc = kt_client_stop();
		if (rc != 0) {
			fprintf(stderr, "stop failed: %d\n", rc);
			return 1;
		}
		printf("stopped\n");
		return 0;
	}

	if (strcmp(argv[1], "drain-stop") == 0) {
		int rc = kt_client_drain_stop();
		if (rc != 0) {
			fprintf(stderr, "drain-stop failed: %d\n", rc);
			return 1;
		}
		printf("draining\n");
		return 0;
	}

	if (strcmp(argv[1], "unload-prep") == 0) {
		int rc = kt_client_prepare_unload();
		if (rc != 0) {
			fprintf(stderr, "prepare_unload failed: %d\n", rc);
			return 1;
		}
		printf("prepared for unload\n");
		return 0;
	}

	if (strcmp(argv[1], "sym-init") == 0)
		return cmd_sym_init();

	if (strcmp(argv[1], "trace") == 0) {
		struct kt_options options;
		if (kt_parse_options(argc, argv, &options))
			return 1;
		return kt_run(&options);
	}

	kt_print_usage(argv[0]);
	return 1;
}

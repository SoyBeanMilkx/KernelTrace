#ifndef KTRACE_BENCH_FIXTURE_CODE_H
#define KTRACE_BENCH_FIXTURE_CODE_H

static const uint32_t sum_code[] = {
	0xaa0003e1, 0xaa1f03e0, 0x8b010000, 0xf1000421, 0x54ffffc1, 0xd65f03c0
};
static const uint32_t ldp_code[] = {
	0x10000141, 0xaa1f03e2, 0xaa1f03e3, 0xa8c10c22, 0xa8ff0c22,
	0xf1000400, 0x54ffffa1, 0x8b030040, 0xd65f03c0
};

#endif

.text
.p2align 2
.global ktrace_bench_sum
.type ktrace_bench_sum, %function
ktrace_bench_sum:
	// Input x0 is a positive iteration count. Return the sum from 1 to x0.
	mov	x1, x0
	mov	x0, xzr
.Lsum:
	add	x0, x0, x1
	subs	x1, x1, #1
	b.ne	.Lsum
	ret
.size ktrace_bench_sum, . - ktrace_bench_sum

.p2align 3
.global ktrace_bench_ldp
.type ktrace_bench_ldp, %function
ktrace_bench_ldp:
	adr	x1, .Lpair_data
	mov	x2, xzr
	mov	x3, xzr
.Lpairs:
	// Each load changes two destination registers and the base register.
	ldp	x2, x3, [x1], #16
	ldp	x2, x3, [x1], #-16
	subs	x0, x0, #1
	b.ne	.Lpairs
	add	x0, x2, x3
	ret
.size ktrace_bench_ldp, . - ktrace_bench_ldp
.p2align 3
.Lpair_data:
	.quad 11, 22, 33, 44
.section .note.GNU-stack,"",%progbits

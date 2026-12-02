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
.section .note.GNU-stack,"",%progbits

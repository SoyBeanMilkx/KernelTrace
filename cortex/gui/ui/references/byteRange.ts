export type ByteRange = { address: bigint; length: number };

export function byteAt(target: EventTarget | null) {
	const element = target instanceof Element ? target : target instanceof Node ? target.parentElement : null;
	const value = element?.closest<HTMLElement>("[data-byte]")?.dataset.byte;
	return value === undefined ? null : BigInt(value);
}

export function rangeBetween(a: bigint, b: bigint): ByteRange {
	return { address: a < b ? a : b, length: Number(a < b ? b - a : a - b) + 1 };
}

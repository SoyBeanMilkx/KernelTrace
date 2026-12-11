use super::super::flow::{Byte, Frontier, Inputs, Span, Transfer};
use smallvec::smallvec;

pub(super) type Checked<T> = Result<T, &'static str>;
pub(super) const MAX_EXPANSION: u64 = 65536;

fn range(base: u64, len: u64) -> Checked<()> {
	if len != 0 && (base == 0 || base.checked_add(len - 1).is_none()) {
		return Err("Invalid recorded memory range");
	}
	Ok(())
}

pub(super) struct Effects<'a> {
	pub live: &'a Frontier,
	pub forward: bool,
	pub flows: Vec<Transfer>,
}

impl Effects<'_> {
	pub fn sink(&mut self, r: u8, size: u8, name: &'static str) {
		if self.forward && self.live.tracks(Span::reg(r, size)) {
			self.flows.push(Transfer::sink(smallvec![Span::reg(r, size)], name));
		}
	}

	pub fn pointer(&mut self, reg: u8) {
		self.flows.push(Transfer::copy(Span::reg(reg, 8), Span::reg(0, 8)));
	}

	pub fn scalar(&mut self, inputs: Inputs, size: u8, label: &'static str) {
		self.flows.push(Transfer::value(inputs, Span::reg(0, size), label));
		if size < 8 {
			self.flows.push(Transfer::value(
				Inputs::new(),
				Span(Byte::Reg(0, size), 8 - size),
				"Upper bits of return register",
			));
		}
	}

	fn spans(&self, base: u64, len: u64, all: bool) -> Checked<Vec<(u64, u8)>> {
		range(base, len)?;
		if !all {
			return Ok(self.live.memory_spans(base, len));
		}
		if len > MAX_EXPANSION {
			return Err("Call dependency exceeds 65,536 bytes in one call");
		}
		Ok((0..len).step_by(255).map(|i| (i, (len - i).min(255) as u8)).collect())
	}

	// The selected VM or kernel value can depend on both lookup arguments and external state.
	pub fn query(
		&mut self,
		ranges: &[(u64, u64)],
		inputs: Inputs,
		size: u8,
		source: &'static str,
	) -> Checked<()> {
		let out = Span::reg(0, size);
		for &(base, len) in ranges {
			for (off, n) in self.spans(base, len, !self.forward && self.live.tracks(out))? {
				self.flows.push(Transfer::lookup(Span(Byte::Mem(base + off), n), out));
			}
		}
		for input in inputs {
			self.flows.push(Transfer::lookup(input, out));
		}
		self.scalar(Inputs::new(), size, source);
		Ok(())
	}

	pub fn memory_sink(&mut self, base: u64, len: u64, label: &'static str) -> Checked<()> {
		if self.forward {
			for (off, n) in self.spans(base, len, false)? {
				self.flows.push(Transfer::sink(smallvec![Span(Byte::Mem(base + off), n)], label));
			}
		}
		Ok(())
	}

	// Buffer contents come from the selected VM object, not from the bits of its handle.
	pub fn vm_buffer(&mut self, base: u64, len: u64, selector: Span, source: &'static str) -> Checked<()> {
		for (off, n) in self.spans(base, len, self.forward && self.live.tracks(selector))? {
			self.flows.push(Transfer::lookup(selector, Span(Byte::Mem(base + off), n)));
		}
		if !self.forward {
			self.fill(base, len, None, source)?;
		}
		Ok(())
	}

	pub fn fill(&mut self, dst: u64, len: u64, input: Option<Span>, label: &'static str) -> Checked<()> {
		let expand = self.forward && input.is_some_and(|s| self.live.tracks(s));
		for (off, n) in self.spans(dst, len, expand)? {
			self.flows.push(Transfer::value(
				input.into_iter().collect(),
				Span(Byte::Mem(dst + off), n),
				label,
			));
		}
		Ok(())
	}

	pub fn copy(&mut self, dst: u64, src: u64, len: u64, overlap: bool) -> Checked<()> {
		range(dst, len)?;
		range(src, len)?;
		if !overlap && dst != src && src.abs_diff(dst) < len {
			return Err("Overlapping source and destination in libc copy");
		}
		for (off, n) in self.live.memory_spans(if self.forward { src } else { dst }, len) {
			self.flows.push(Transfer::copy(Span(Byte::Mem(src + off), n), Span(Byte::Mem(dst + off), n)));
		}
		if self.forward {
			self.fill(dst, len, None, "")?;
		}
		Ok(())
	}

	pub fn field(&mut self, src: u64, len: u64, dst: u64, size: u8) -> Checked<()> {
		range(dst, u64::from(size))?;
		let out = Span(Byte::Mem(dst), size);
		for (off, n) in self.spans(src, len, !self.forward && self.live.tracks(out))? {
			self.flows.push(Transfer::value(smallvec![Span(Byte::Mem(src + off), n)], out, ""));
		}
		if self.forward || len == 0 {
			self.flows.push(Transfer::value(Inputs::new(), out, "Conversion result"));
		}
		Ok(())
	}

	pub fn reduce(&mut self, ranges: &[(u64, u64)], inputs: Inputs, size: u8) -> Checked<()> {
		let out = Span::reg(0, size);
		let needed = !self.forward && self.live.tracks(out);
		let mut has_input = !inputs.is_empty();
		for &(addr, len) in ranges {
			for (off, n) in self.spans(addr, len, needed)? {
				self.flows.push(Transfer::value(smallvec![Span(Byte::Mem(addr + off), n)], out, ""));
				has_input = true;
			}
		}
		if !inputs.is_empty() || !has_input || self.forward {
			self.scalar(inputs, size, "Libc result");
		} else if size < 8 {
			self.flows.push(Transfer::value(
				Inputs::new(),
				Span(Byte::Reg(0, size), 8 - size),
				"Upper bits of return register",
			));
		}
		Ok(())
	}
}

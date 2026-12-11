use super::effects::{Checked, Effects, MAX_EXPANSION};
use super::evidence::address;
use super::{Inputs, LibcCall, Registers};

fn space(b: u8) -> bool {
	matches!(b, b' ' | 9..=13)
}

struct Conversion {
	skip: bool,
	width: usize,
	size: u8,
	kind: u8,
}

fn take(fmt: &[u8], pos: &mut usize, b: u8) -> bool {
	if fmt.get(*pos) != Some(&b) {
		return false;
	}
	*pos += 1;
	true
}

impl Conversion {
	fn read(fmt: &[u8], pos: &mut usize) -> Checked<Self> {
		let skip = take(fmt, pos, b'*');
		let mut width = 0usize;
		while let Some(&b) = fmt.get(*pos).filter(|b| b.is_ascii_digit()) {
			width = width
				.checked_mul(10)
				.and_then(|w| w.checked_add(usize::from(b - b'0')))
				.ok_or("Invalid scanf field width")?;
			*pos += 1;
		}
		let size = if take(fmt, pos, b'l') {
			take(fmt, pos, b'l');
			8
		} else if take(fmt, pos, b'h') {
			if take(fmt, pos, b'h') { 1 } else { 2 }
		} else {
			4
		};
		let kind = *fmt.get(*pos).ok_or("Incomplete scanf conversion")?;
		*pos += 1;
		if !matches!(kind, b'd' | b'u' | b'x' | b'X' | b'p' | b'c' | b's' | b'n')
			|| matches!(kind, b'c' | b's' | b'p') && size != 4
		{
			return Err("Unmodeled scanf conversion");
		}
		Ok(Self {
			skip,
			width: if width > 0 {
				width
			} else if kind == b'c' {
				1
			} else {
				usize::MAX
			},
			size: if kind == b'p' { 8 } else { size },
			kind,
		})
	}

	fn consumed(&self, rest: &[u8]) -> Checked<usize> {
		let token = &rest[..rest.len().min(self.width)];
		match self.kind {
			b'n' => Ok(0),
			b'c' => {
				if token.len() == self.width {
					Ok(token.len())
				} else {
					Err("Incomplete scanf character field")
				}
			}
			b's' => Ok(token.iter().take_while(|&&b| !space(b)).count()),
			_ => {
				let hex = matches!(self.kind, b'x' | b'X' | b'p');
				let mut start = usize::from(matches!(token.first(), Some(b'+' | b'-')));
				if hex && token.get(start..start + 2).is_some_and(|s| s.eq_ignore_ascii_case(b"0x")) {
					start += 2;
				}
				let digits = token[start..]
					.iter()
					.take_while(|b| if hex { b.is_ascii_hexdigit() } else { b.is_ascii_digit() })
					.count();
				Ok(if digits > 0 { start + digits } else { 0 })
			}
		}
	}
}

impl LibcCall<'_, '_> {
	fn cstring(&self, base: u64) -> Checked<Vec<u8>> {
		let mut out = Vec::new();
		for i in 0..MAX_EXPANSION {
			let b = self.evidence.byte(address(base, i)?)?;
			if b == 0 {
				return Ok(out);
			}
			out.push(b);
		}
		Err("scanf input exceeds evidence limit")
	}

	pub(super) fn scan(&self, e: &mut Effects, r: &Registers, ret: u64) -> Checked<()> {
		let input = self.cstring(r[0])?;
		let fmt = self.cstring(r[1])?;
		let (mut i, mut f, mut arg, mut count, mut inspected) = (0, 0, 2usize, 0i32, 0usize);
		let mut writes = Vec::<(u64, u64)>::new();
		let mut protect = vec![(r[0], input.len() as u64 + 1), (r[1], fmt.len() as u64 + 1)];
		e.sink(0, 8, "Input address");
		e.sink(1, 8, "Format address");
		while f < fmt.len() {
			let b = fmt[f];
			f += 1;
			if space(b) {
				while input.get(i).is_some_and(|b| space(*b)) {
					i += 1;
				}
				inspected = inspected.max(i + 1);
				continue;
			}
			if b != b'%' || take(&fmt, &mut f, b'%') {
				inspected = inspected.max(i + 1);
				if input.get(i) != Some(&b) {
					break;
				}
				i += 1;
				continue;
			}
			let spec = Conversion::read(&fmt, &mut f)?;
			if !matches!(spec.kind, b'c' | b'n') {
				while input.get(i).is_some_and(|b| space(*b)) {
					i += 1;
				}
			}
			let n = spec.consumed(&input[i..])?;
			let lookahead = spec.kind != b'n' && spec.kind != b'c' && n < spec.width;
			inspected = inspected.max(i + n + usize::from(lookahead));
			if n == 0 && spec.kind != b'n' {
				break;
			}
			if !spec.skip {
				let dst = if arg < 8 {
					e.sink(arg as u8, 8, "Output address");
					r[arg]
				} else {
					let slot = address(r[31], (arg - 8) as u64 * 8)?;
					let mut ptr = [0; 8];
					for (j, b) in ptr.iter_mut().enumerate() {
						*b = self.evidence.byte(address(slot, j as u64)?)?;
					}
					protect.push((slot, 8));
					u64::from_le_bytes(ptr)
				};
				arg += 1;
				let bytes = match spec.kind {
					b's' => n as u64 + 1,
					b'c' => n as u64,
					_ => u64::from(spec.size),
				};
				let end = dst.checked_add(bytes).filter(|_| dst != 0).ok_or("Invalid scanf output range")?;
				if writes.iter().any(|&(a, z)| dst < z && a < end) {
					return Err("Overlapping scanf outputs");
				}
				writes.push((dst, end));
				let src = address(r[0], i as u64)?;
				match spec.kind {
					b's' | b'c' => {
						e.copy(dst, src, n as u64, false)?;
						if spec.kind == b's' {
							e.fill(address(dst, n as u64)?, 1, None, "String terminator")?;
						}
					}
					b'n' => e.field(r[0], i as u64, dst, spec.size)?,
					_ => e.field(src, n as u64, dst, spec.size)?,
				}
				if spec.kind != b'n' {
					count += 1;
				}
			}
			i += n;
		}
		if count != ret as i32 {
			return Err("Parsed scanf assignments differ from recorded result");
		}
		if writes.iter().any(|&(a, z)| protect.iter().any(|&(p, n)| p < z && a < p.saturating_add(n))) {
			return Err("Overlapping scanf input and output");
		}
		e.reduce(&[(r[0], inspected as u64), (r[1], f as u64)], Inputs::new(), 4)
	}
}

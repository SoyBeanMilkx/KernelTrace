use std::path::Path;
use std::sync::{OnceLock, RwLock};

use super::index::TraceIndex;
use super::strings::{StringFilter, printable_strings};
use crate::error::{CortexError, Result};
use crate::format::elf::{MainSoSymbols, StaticImage};

#[derive(Clone)]
pub struct SoString {
	pub offset: u64,
	pub text: Box<str>,
}

#[derive(Default)]
pub(super) struct SoStrings {
	pub image: StaticImage,
	pub replacement: Option<MainSoSymbols>,
	rows: OnceLock<Vec<SoString>>,
	filter: StringFilter,
}

impl From<StaticImage> for RwLock<SoStrings> {
	fn from(image: StaticImage) -> Self {
		RwLock::new(SoStrings {
			image,
			..SoStrings::default()
		})
	}
}

impl SoStrings {
	fn rows(&self) -> &[SoString] {
		self.rows.get_or_init(|| {
			let mut rows: Vec<_> = self
				.image
				.segments()
				.flat_map(|seg| {
					printable_strings(&seg.bytes).filter_map(|(i, text)| {
						Some(SoString {
							offset: seg.offset.checked_add(i as u64)?,
							text: text.into(),
						})
					})
				})
				.collect();
			rows.sort_unstable_by_key(|s| s.offset);
			rows
		})
	}
}

impl TraceIndex {
	pub fn attach_so_image(&self, path: &Path) -> Result<()> {
		let data = self.workspace()?;
		let mut symbols = MainSoSymbols::load_file(path, &self.session_info().module_name)?;
		let image = std::mem::take(&mut symbols.static_segments);
		if image.segments().next().is_none() {
			return Err(CortexError::InvalidFormat(
				"SO has no file-backed load segments".into(),
			));
		}
		*data.so.write().unwrap() = SoStrings {
			image,
			replacement: Some(symbols),
			..SoStrings::default()
		};
		self.flows.lock().unwrap().archived = false;
		Ok(())
	}

	pub fn so_string_page(
		&self,
		query: &str,
		start: usize,
		count: usize,
	) -> Result<Option<(usize, Vec<SoString>)>> {
		let so = self.workspace()?.so.read().unwrap();
		if so.image.segments().next().is_none() {
			return Ok(None);
		}
		let (total, rows) = so.filter.page(so.rows(), None, query, start, count, |s| s.text.contains(query));
		Ok(Some((total, rows.into_iter().cloned().collect())))
	}

	pub fn so_bytes(&self, address: u64, size: usize) -> Result<Vec<Option<u8>>> {
		let mut bytes = vec![None; size];
		let so = self.workspace()?.so.read().unwrap();
		for seg in so.image.segments() {
			let Some(start) = self.session_info().module_base.checked_add(seg.offset) else {
				continue;
			};
			let lo = start.max(address);
			let hi = start
				.saturating_add(seg.bytes.len() as u64)
				.min(address.saturating_add(size as u64));
			if lo >= hi {
				continue;
			}
			for (dst, &b) in bytes[(lo - address) as usize..(hi - address) as usize]
				.iter_mut()
				.zip(&seg.bytes[(lo - start) as usize..(hi - start) as usize])
			{
				*dst = Some(b);
			}
		}
		Ok(bytes)
	}
}

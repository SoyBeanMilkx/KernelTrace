use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

const DISK_RESERVE: u64 = 1 << 30;
const SPACE_CHECK_INTERVAL: u64 = 64 << 20;
const MEMORY_LIMIT: u64 = 4 << 30;

#[derive(Default)]
pub(super) struct Backing {
	file: Option<File>,
	file_len: u64,
	tail: Vec<(u64, Vec<u8>)>,
	len: u64,
}

impl Backing {
	pub fn archive(file: File, len: u64) -> Self {
		Self {
			file: Some(file),
			file_len: len,
			len,
			tail: Vec::new(),
		}
	}

	pub fn len(&self) -> u64 {
		self.len
	}

	pub fn read_at(&mut self, mut offset: u64, mut buf: &mut [u8]) -> io::Result<()> {
		if offset > self.len || buf.len() as u64 > self.len - offset {
			return Err(io::ErrorKind::UnexpectedEof.into());
		}
		if offset < self.file_len {
			let n = (self.file_len - offset).min(buf.len() as u64) as usize;
			let file = self.file.as_mut().unwrap();
			file.seek(SeekFrom::Start(offset))?;
			file.read_exact(&mut buf[..n])?;
			offset += n as u64;
			buf = &mut buf[n..];
		}
		if !buf.is_empty() {
			let first = self.tail.partition_point(|(start, _)| *start <= offset) - 1;
			for (start, bytes) in &self.tail[first..] {
				let bytes = &bytes[(offset - start) as usize..];
				let n = buf.len().min(bytes.len());
				buf[..n].copy_from_slice(&bytes[..n]);
				buf = &mut buf[n..];
				if buf.is_empty() {
					break;
				}
				offset += n as u64;
			}
		}
		Ok(())
	}
}

pub(super) struct IndexWriter<'a> {
	pub backing: Backing,
	directory: &'a Path,
	disk_budget: Option<u64>,
}

fn out_of_space(err: &io::Error) -> bool {
	matches!(
		err.kind(),
		io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded
	)
}

impl<'a> IndexWriter<'a> {
	pub fn new(directory: &'a Path) -> io::Result<Self> {
		let file = match tempfile::tempfile_in(directory) {
			Ok(file) => Some(file),
			Err(err) if out_of_space(&err) => None,
			Err(err) => {
				return Err(io::Error::new(
					err.kind(),
					format!(
						"Cannot create temporary index in {}: {err}",
						directory.display()
					),
				));
			}
		};
		Ok(Self {
			backing: Backing {
				file,
				..Backing::default()
			},
			directory,
			disk_budget: Some(0),
		})
	}
}

impl Write for IndexWriter<'_> {
	fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
		if buf.is_empty() {
			return Ok(0);
		}
		let store = &mut self.backing;
		if let (Some(file), Some(budget)) = (&mut store.file, &mut self.disk_budget) {
			if *budget == 0 {
				*budget = fs2::available_space(self.directory)
					.map_or(SPACE_CHECK_INTERVAL, |free| {
						free.saturating_sub(DISK_RESERVE).min(SPACE_CHECK_INTERVAL)
					});
			}
			let n = buf.len().min(*budget as usize);
			if n > 0 {
				match file.write(&buf[..n]) {
					Ok(written) => {
						store.file_len += written as u64;
						store.len = store.file_len;
						*budget -= written as u64;
						return Ok(written);
					}
					Err(err) if out_of_space(&err) => {}
					Err(err) => return Err(err),
				}
			}
		}
		self.disk_budget = None;
		let exhausted = || {
			io::Error::new(
				io::ErrorKind::StorageFull,
				format!(
					"Insufficient temporary index space in {}",
					self.directory.display()
				),
			)
		};
		if store.len - store.file_len + buf.len() as u64 > MEMORY_LIMIT {
			return Err(exhausted());
		}
		let mut bytes = Vec::new();
		bytes
			.try_reserve_exact(buf.len())
			.map_err(|_| exhausted())?;
		bytes.extend_from_slice(buf);
		store.tail.try_reserve(1).map_err(|_| exhausted())?;
		store.tail.push((store.len, bytes));
		store.len += buf.len() as u64;
		Ok(buf.len())
	}

	fn flush(&mut self) -> io::Result<()> {
		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn reads_span_disk_and_multiple_memory_chunks() {
		let dir = tempfile::tempdir().unwrap();
		let mut writer = IndexWriter::new(dir.path()).unwrap();
		writer.disk_budget = Some(3);
		assert_eq!(writer.write(b"abcdef").unwrap(), 3);
		writer.disk_budget = None;
		writer.write_all(b"def").unwrap();
		writer.write_all(b"gh").unwrap();
		let mut backing = writer.backing;
		let expected = b"abcdefgh";
		assert_eq!(backing.len(), expected.len() as u64);
		for start in 0..=expected.len() {
			for end in start..=expected.len() {
				let mut buf = vec![0; end - start];
				backing.read_at(start as u64, &mut buf).unwrap();
				assert_eq!(buf, expected[start..end]);
			}
		}
		assert_eq!(
			backing.read_at(7, &mut [0; 2]).unwrap_err().kind(),
			io::ErrorKind::UnexpectedEof
		);
	}
}

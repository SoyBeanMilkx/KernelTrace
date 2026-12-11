use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;

use crate::error::Result;
use crate::format::{
	KTRACE_FILE_MAGIC, KTRACE_FILE_VERSION_V2, KTRACE_HEADER_SIZE, KTRACE_MAX_RANGES,
	KTRACE_RECORD_HDR_SIZE, KTRACE_TLV_HDR_SIZE, KTRACE_TRAILER_FOOTER_SIZE, KTRACE_TRAILER_MAGIC,
	KTRACE_TRAILER_VERSION, KT_TLV_MAPS, KT_TLV_META, KT_TLV_SYMS, KtrHeader, KtrTrailer,
	RawRecord,
};
use crate::model::TrailerMetaInfo;

const WRITE_BUF_BYTES: usize = 2 * 1024 * 1024;

pub struct KtrWriter {
	writer: BufWriter<File>,
	bytes_written: u64,
	record_count: u64,
}

impl KtrWriter {
	pub fn create<P: AsRef<Path>>(path: P, header: &KtrHeader) -> Result<Self> {
		let file = File::create(path)?;
		let mut writer = BufWriter::with_capacity(WRITE_BUF_BYTES, file);
		let hdr_bytes = encode_header(header, KTRACE_FILE_VERSION_V2);
		writer.write_all(&hdr_bytes)?;
		Ok(Self {
			writer,
			bytes_written: KTRACE_HEADER_SIZE as u64,
			record_count: 0,
		})
	}

	pub fn write_record(&mut self, rec: &RawRecord) -> Result<()> {
		let mut hdr = [0u8; KTRACE_RECORD_HDR_SIZE];
		hdr[0x00..0x08].copy_from_slice(&rec.timestamp.to_le_bytes());
		hdr[0x08..0x10].copy_from_slice(&rec.pc.to_le_bytes());
		hdr[0x10..0x18].copy_from_slice(&rec.reg_mask.to_le_bytes());
		hdr[0x18..0x1C].copy_from_slice(&rec.tid.to_le_bytes());
		hdr[0x1C..0x20].copy_from_slice(&rec.insn.to_le_bytes());
		hdr[0x20..0x22].copy_from_slice(&rec.cpu.to_le_bytes());
		hdr[0x22..0x24].copy_from_slice(&rec.flags.to_le_bytes());
		hdr[0x24..0x28].copy_from_slice(&rec.invocation_id.to_le_bytes());
		self.writer.write_all(&hdr)?;
		self.bytes_written += KTRACE_RECORD_HDR_SIZE as u64;

		for &val in rec.reg_slice() {
			self.writer.write_all(&val.to_le_bytes())?;
			self.bytes_written += 8;
		}
		if (rec.flags & crate::format::KTRACE_REC_MEM_SNAP) == 0 {
			self.record_count += 1;
		}
		Ok(())
	}

	pub fn finish_with_trailer(mut self, src_trailer: &KtrTrailer) -> Result<u64> {
		let trailer_offset = self.bytes_written;
		let mut trailer_bytes = 0u64;
		let mut tlv_count = 0u32;

		let mut meta = src_trailer.meta.clone().unwrap_or(TrailerMetaInfo {
			cntfrq: 0,
			total_steps: self.record_count,
			dropped_records: 0,
			atomic_skips: 0,
			ext_skips: 0,
			cfg_flags: 0,
		});
		meta.total_steps = self.record_count;
		let meta_bytes = encode_meta(&meta);
		write_tlv(&mut self.writer, KT_TLV_META, &meta_bytes, &mut trailer_bytes, &mut tlv_count)?;

		if let Some(maps_raw) = &src_trailer.maps_raw
			&& !maps_raw.is_empty()
		{
			write_tlv(
				&mut self.writer,
				KT_TLV_MAPS,
				maps_raw.as_bytes(),
				&mut trailer_bytes,
				&mut tlv_count,
			)?;
		}

		for blob in &src_trailer.raw_sym_blobs {
			if !blob.is_empty() {
				write_tlv(&mut self.writer, KT_TLV_SYMS, blob, &mut trailer_bytes, &mut tlv_count)?;
			}
		}

		let trailer_size = trailer_bytes + KTRACE_TRAILER_FOOTER_SIZE as u64;
		let mut ftr = [0u8; KTRACE_TRAILER_FOOTER_SIZE];
		ftr[0x00..0x08].copy_from_slice(&trailer_offset.to_le_bytes());
		ftr[0x08..0x10].copy_from_slice(&trailer_size.to_le_bytes());
		ftr[0x10..0x14].copy_from_slice(&tlv_count.to_le_bytes());
		ftr[0x14..0x18].copy_from_slice(&0u32.to_le_bytes());
		ftr[0x18..0x1C].copy_from_slice(&KTRACE_TRAILER_MAGIC.to_le_bytes());
		ftr[0x1C..0x20].copy_from_slice(&KTRACE_TRAILER_VERSION.to_le_bytes());
		self.writer.write_all(&ftr)?;
		self.writer.flush()?;
		Ok(self.record_count)
	}
}

fn write_tlv(
	writer: &mut BufWriter<File>,
	tlv_type: u32,
	payload: &[u8],
	bytes_written: &mut u64,
	tlv_count: &mut u32,
) -> Result<()> {
	let mut hdr = [0u8; KTRACE_TLV_HDR_SIZE];
	hdr[0..4].copy_from_slice(&tlv_type.to_le_bytes());
	hdr[4..8].copy_from_slice(&(payload.len() as u32).to_le_bytes());
	writer.write_all(&hdr)?;
	writer.write_all(payload)?;
	*bytes_written += (KTRACE_TLV_HDR_SIZE + payload.len()) as u64;
	*tlv_count += 1;
	Ok(())
}

fn encode_header(header: &KtrHeader, version: u32) -> [u8; KTRACE_HEADER_SIZE] {
	let mut buf = [0u8; KTRACE_HEADER_SIZE];
	let range_count = header.ranges.len().min(KTRACE_MAX_RANGES);
	buf[0x00..0x04].copy_from_slice(&KTRACE_FILE_MAGIC.to_le_bytes());
	buf[0x04..0x08].copy_from_slice(&version.to_le_bytes());
	buf[0x08..0x0C].copy_from_slice(&header.target_pid.to_le_bytes());
	buf[0x0C..0x10].copy_from_slice(&(range_count as u32).to_le_bytes());
	buf[0x10..0x18].copy_from_slice(&header.module_base.to_le_bytes());
	buf[0x18..0x20].copy_from_slice(&header.entry_pc.to_le_bytes());
	let name_bytes = header.module_name.as_bytes();
	let copy_len = name_bytes.len().min(127);
	buf[0x20..0x20 + copy_len].copy_from_slice(&name_bytes[..copy_len]);
	for (i, r) in header.ranges.iter().take(range_count).enumerate() {
		let off = 0xA0 + i * 16;
		buf[off..off + 8].copy_from_slice(&r.start.to_le_bytes());
		buf[off + 8..off + 16].copy_from_slice(&r.end.to_le_bytes());
	}
	buf
}

fn encode_meta(meta: &TrailerMetaInfo) -> [u8; 48] {
	let mut buf = [0u8; 48];
	buf[0x00..0x08].copy_from_slice(&meta.cntfrq.to_le_bytes());
	buf[0x08..0x10].copy_from_slice(&meta.total_steps.to_le_bytes());
	buf[0x10..0x18].copy_from_slice(&meta.dropped_records.to_le_bytes());
	buf[0x18..0x20].copy_from_slice(&meta.atomic_skips.to_le_bytes());
	buf[0x20..0x28].copy_from_slice(&meta.ext_skips.to_le_bytes());
	buf[0x28..0x2C].copy_from_slice(&meta.cfg_flags.to_le_bytes());
	buf
}

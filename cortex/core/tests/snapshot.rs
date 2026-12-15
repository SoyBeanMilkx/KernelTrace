use cortex_core::KtrFile;
use cortex_core::engine::index::TraceIndex;
use cortex_core::format::{
	KT_TLV_META, KTRACE_FILE_MAGIC, KTRACE_HEADER_SIZE, KTRACE_RECORD_HDR_SIZE, KTRACE_TRAILER_MAGIC,
	KTRACE_TRAILER_VERSION, KTRACE_TRAILER_FOOTER_SIZE,
};
use cortex_core::model::Integrity;

#[test]
fn snapshot_read_errors_are_distinct_from_record_loss() {
	let dir = tempfile::tempdir().unwrap();
	for (flags, raw, count) in [
		(3u32, 9u32, None),
		(35, 9, Some(9)),
		(67, 0, Some(0)),
		(99, u32::MAX, Some(u32::MAX)),
	] {
		let mut bytes = vec![0; KTRACE_HEADER_SIZE + KTRACE_RECORD_HDR_SIZE];
		bytes[..4].copy_from_slice(&KTRACE_FILE_MAGIC.to_le_bytes());
		bytes[4] = 2;
		bytes[KTRACE_HEADER_SIZE + 24] = 1;
		let trailer = bytes.len() as u64;
		let mut meta = [0u8; 104];
		meta[8] = 1;
		meta[44..48].copy_from_slice(&raw.to_le_bytes());
		meta[56] = KTRACE_RECORD_HDR_SIZE as u8;
		meta[64] = KTRACE_RECORD_HDR_SIZE as u8;
		meta[96] = 1;
		meta[100..].copy_from_slice(&flags.to_le_bytes());
		bytes.extend(KT_TLV_META.to_le_bytes());
		bytes.extend((meta.len() as u32).to_le_bytes());
		bytes.extend(meta);
		let size = bytes.len() as u64 - trailer + KTRACE_TRAILER_FOOTER_SIZE as u64;
		bytes.extend(trailer.to_le_bytes());
		bytes.extend(size.to_le_bytes());
		for word in [1, 0, KTRACE_TRAILER_MAGIC, KTRACE_TRAILER_VERSION] {
			bytes.extend(word.to_le_bytes());
		}
		let raw = dir.path().join(format!("{flags}.ktr"));
		let archive = raw.with_extension("atr");
		std::fs::write(&raw, bytes).unwrap();
		let index = TraceIndex::new(KtrFile::open(raw).unwrap());
		index.prepare().unwrap();
		index.save_atr(&archive).unwrap();
		let reopened = TraceIndex::open_atr(&archive).unwrap();
		for trace in [&index, &reopened] {
			let capture = &trace.session_info().capture;
			assert_eq!(capture.snap_read_errors, count);
			assert_eq!(capture.dropped_snap, Some(0));
			assert_eq!(capture.integrity, Integrity::Complete);
		}
	}
}

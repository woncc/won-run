//! Only query, enumerate and read the existing NTFS journal. Never provision it.
use anyhow::{Result, bail, ensure};
use goz_core::{
    index::{LinkTarget, VolumeIndex, WtfName},
    layout::{RECOMMENDED_LAYOUT_FLAGS, walk_layout_buffer},
    query::resolve_scope,
    usn::record::walk_journal_buffer,
};
use goz_winfs::{
    JournalInfo, JournalQuery, VolumeHandle, VolumeInfo, link_paths, mft_record_count, open_volume,
    query_file_layout, query_usn_journal, read_usn_journal, stat_file,
};
use std::{
    fs::{self, File},
    io::{BufReader, BufWriter, Read, Write},
    path::Path,
    sync::{Arc, RwLock},
    time::Duration,
};
use won_run::search::{Catalog, empty, insert};

pub type Slot = Arc<RwLock<Result<Catalog, String>>>;
fn save(path: &Path, db: &Catalog, id: u64, cursor: i64) -> Result<()> {
    let tmp = path.with_extension("partial");
    let mut out = BufWriter::with_capacity(262144, File::create(&tmp)?);
    let mut hash = crc32fast::Hasher::new();
    let mut put = |b: &[u8]| {
        hash.update(b);
        out.write_all(b)
    };
    put(b"WRI1")?;
    put(&id.to_le_bytes())?;
    put(&cursor.to_le_bytes())?;
    for i in db.index.live_entries() {
        if db.index.is_synthetic(i) {
            continue;
        }
        let e = db.index.entry(i);
        put(&e.frn().0.to_le_bytes())?;
        put(&db.index.entry(e.parent()).frn().0.to_le_bytes())?;
        put(&e.size().unwrap_or(u64::MAX).to_le_bytes())?;
        put(&[e.is_dir() as u8])?;
        let name = e.name();
        put(&(name.len() as u16).to_le_bytes())?;
        put(&name)?;
    }
    put(&u64::MAX.to_le_bytes())?;
    out.write_all(&hash.finalize().to_le_bytes())?;
    out.flush()?;
    out.get_ref().sync_all()?;
    drop(out);
    fs::rename(tmp, path)?;
    Ok(())
}
fn load(path: &Path, j: JournalInfo, count: u64) -> Result<(VolumeIndex, i64)> {
    let mut file = BufReader::with_capacity(262144, File::open(path)?);
    let mut hash = crc32fast::Hasher::new();
    let mut get = |b: &mut [u8]| -> Result<()> {
        file.read_exact(b)?;
        hash.update(b);
        Ok(())
    };
    let mut hdr = [0; 20];
    get(&mut hdr)?;
    ensure!(&hdr[..4] == b"WRI1" && hdr[4..12] == j.journal_id.to_le_bytes());
    let cursor = i64::from_le_bytes(hdr[12..].try_into()?);
    ensure!((j.first_usn.max(j.lowest_valid_usn)..=j.next_usn).contains(&cursor));
    let mut idx = empty();
    idx.reserve_for_records(count);
    loop {
        let mut id = [0; 8];
        get(&mut id)?;
        let id = u64::from_le_bytes(id);
        if id == u64::MAX {
            break;
        }
        let mut buf = [0; 19];
        get(&mut buf)?;
        let parent = u64::from_le_bytes(buf[..8].try_into()?);
        let size = u64::from_le_bytes(buf[8..16].try_into()?);
        let len = u16::from_le_bytes(buf[17..].try_into()?) as usize;
        ensure!((1..=1024).contains(&len));
        let mut name = vec![0; len];
        get(&mut name)?;
        insert(
            &mut idx,
            id,
            parent,
            name,
            buf[16] != 0,
            (size != u64::MAX).then_some(size),
        );
    }
    let mut crc = [0; 4];
    file.read_exact(&mut crc)?;
    ensure!(hash.finalize().to_le_bytes() == crc);
    Ok((idx, cursor))
}
#[derive(Default)]
struct Pending {
    stats: std::collections::HashSet<goz_core::types::Frn>,
    links: std::collections::HashSet<goz_core::types::Frn>,
}
fn apply(db: &mut Catalog, h: &VolumeHandle, buf: &[u8], pending: &mut Pending) -> Result<i64> {
    let batch = walk_journal_buffer(buf)?;
    if !batch.records.is_empty() {
        let actions = db.apply(&batch.records);
        pending.stats.extend(actions.needs_stat);
        pending.links.extend(actions.needs_link_reconcile);
        pending.stats.retain(|&frn| {
            if db.index.head_of(frn).is_none() {
                return false;
            }
            if let Ok(Some(s)) = stat_file(h, frn.0) {
                db.index.set_stat(frn, s.size, s.mtime_ft);
                return false;
            }
            true
        });
        pending.links.retain(|&frn| {
            if db.index.head_of(frn).is_none() {
                return false;
            }
            if let Ok(Some(paths)) = link_paths(h, frn.0) {
                let targets: Option<Vec<_>> = paths
                    .iter()
                    .map(|wide| {
                        let mut bytes = vec![];
                        let lossy = !goz_core::wtf8::from_utf16(wide, &mut bytes);
                        let n = bytes.iter().rposition(|b| *b == b'\\').map_or(0, |i| i + 1);
                        Some(LinkTarget {
                            parent: resolve_scope(&db.index, &bytes[..n.saturating_sub(1)], false)?,
                            name: WtfName::new(bytes[n..].to_vec(), lossy),
                        })
                    })
                    .collect();
                if let Some(links) = targets
                    && !links.is_empty()
                {
                    db.index.reconcile_links(frn, &links);
                    return false;
                }
            }
            true
        });
    }
    Ok(batch.next_usn)
}
fn run(v: &VolumeInfo, root: &str, slot: &Slot, cache: &Path) -> Result<()> {
    let h = open_volume(&v.guid_path)?;
    let JournalQuery::Active(j) = query_usn_journal(&h)? else {
        bail!("USN 不可用，请选普通模式")
    };
    let path = cache.join(format!(
        "{}.wri",
        v.guid_path
            .trim_end_matches('\\')
            .rsplit('\\')
            .next()
            .unwrap()
    ));
    let count = mft_record_count(&h)?;
    let mut buf = vec![0u8; 1024 * 1024];
    let (index, mut cursor, restored) = if let Ok((index, cursor)) = load(&path, j, count) {
        (index, cursor, true)
    } else {
        let mut idx = empty();
        idx.reserve_for_records(count);
        let mut first = true;
        while let Some(n) = query_file_layout(&h, RECOMMENDED_LAYOUT_FLAGS, first, &mut buf)? {
            first = false;
            for f in walk_layout_buffer(&buf[..n])? {
                idx.insert_layout(&f)
            }
        }
        (idx, j.next_usn, false)
    };
    let mut db = Catalog::new(index, root.into());
    db.restored = restored;
    let mut batches = 0;
    let mut pending = Pending::default();
    let original_cursor = cursor;
    loop {
        let n = read_usn_journal(&h, cursor, j.journal_id, u32::MAX, 0, &mut buf)?;
        if n <= 8 {
            break;
        }
        cursor = apply(&mut db, &h, &buf[..n], &mut pending)?;
        batches += 1;
    }
    if !restored || batches > 4 {
        let checkpoint = if pending.stats.is_empty() && pending.links.is_empty() {
            cursor
        } else {
            original_cursor
        };
        save(&path, &db, j.journal_id, checkpoint)?
    }
    db.bytes = fs::metadata(&path)?.len();
    db.index.pack_columns();
    *slot.write().unwrap() = Ok(db);
    buf.truncate(128 * 1024);
    buf.shrink_to_fit();
    loop {
        // Wait in NTFS, without an idle polling loop.
        let n = read_usn_journal(&h, cursor, j.journal_id, u32::MAX, 1, &mut buf)?;
        let mut state = slot.write().unwrap();
        cursor = apply(state.as_mut().unwrap(), &h, &buf[..n], &mut pending)?;
    }
}
pub fn watch(v: VolumeInfo, root: String, slot: Slot, cache: &Path) {
    loop {
        if let Err(e) = run(&v, &root, &slot, cache) {
            *slot.write().unwrap() = Err(format!("{root} {e} · 可切换普通模式"));
            std::thread::sleep(Duration::from_secs(8));
        }
    }
}

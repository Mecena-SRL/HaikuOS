//! Shared explicit Save As. Never overwrite an imported office package.
use crate::app::{AppKind, Ctx, Req};
use crate::fs::{Id, Kind};
use alloc::{format, vec::Vec};

pub fn notify(cx: &mut Ctx, app: AppKind, body: &str) {
    cx.reqs.push(Req::Notify { app, title: app.name().into(), body: body.into() });
}

pub fn save_copy(cx: &mut Ctx, app: AppKind, source: Option<Id>, data: Vec<u8>, ext: &str) -> Option<Id> {
    if !matches!((app, ext), (AppKind::Griglia, "xlsx" | "csv" | "ods") | (AppKind::Scena, "pptx" | "pdf") | (AppKind::Notes, "pdf" | "docx" | "pptx") | (AppKind::Base, "pdf" | "csv" | "xlsx")) {
        notify(cx, app, "Formato di destinazione non supportato.");
        return None;
    }
    const MAX_BYTES: usize = 4 << 20;
    if data.len() > MAX_BYTES {
        notify(cx, app, "Il file supera il limite di 4 MB.");
        return None;
    }
    let base = source.and_then(|id| cx.fs.get(id))
        .map(|n| n.name.rsplit_once('.').map_or(n.name.as_str(), |(stem, _)| stem))
        .filter(|stem| !stem.is_empty()).unwrap_or("Senza titolo");
    let dir = cx.fs.docs;
    let name = cx.fs.free_name(dir, &format!("{base}.{ext}"));
    if cx.office_store.is_some_and(|write| !write(&name, &data, false)) {
        notify(cx, app, "Copia non salvata sul disco. Le modifiche restano nella finestra.");
        return None;
    }
    let size = data.len() as u64;
    let id = cx.fs.add(dir, &name, Kind::Office(data), size, cx.now_min);
    Some(id)
}

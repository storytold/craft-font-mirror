//! A minimal sfnt font made for the tests: name, OS/2, cmap and post tables, no outlines.
//! Own work; no third-party font data.

pub struct Spec<'a> {
    pub family: &'a str,
    pub copyright: &'a str,
    pub id13: Option<&'a str>,
    pub id14: Option<&'a str>,
    pub fstype: u16,
    pub chars: &'a [u32],
}

fn u16be(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn u32be(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_be_bytes());
}

fn name_table(spec: &Spec) -> Vec<u8> {
    let mut strings: Vec<(u16, &str)> = vec![
        (0, spec.copyright),
        (1, spec.family),
        (2, "Regular"),
        (4, spec.family),
        (5, "Version 1.000"),
        (6, "Test-Regular"),
    ];
    if let Some(v) = spec.id13 {
        strings.push((13, v));
    }
    if let Some(v) = spec.id14 {
        strings.push((14, v));
    }
    let mut storage = Vec::new();
    let mut records = Vec::new();
    for (id, text) in &strings {
        let utf16: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
        for v in [3, 1, 0x409, *id, utf16.len() as u16, storage.len() as u16] {
            u16be(&mut records, v);
        }
        storage.extend(utf16);
    }
    let mut out = Vec::new();
    u16be(&mut out, 0);
    u16be(&mut out, strings.len() as u16);
    u16be(&mut out, 6 + records.len() as u16);
    out.extend(records);
    out.extend(storage);
    out
}

fn os2_table(fstype: u16) -> Vec<u8> {
    let mut t = vec![0u8; 96];
    let mut put = |at: usize, v: u16| {
        if let Some(dst) = t.get_mut(at..at + 2) {
            dst.copy_from_slice(&v.to_be_bytes());
        }
    };
    put(0, 4);
    put(4, 400);
    put(6, 5);
    put(8, fstype);
    t
}

fn cmap_table(chars: &[u32]) -> Vec<u8> {
    let mut sub = Vec::new();
    u16be(&mut sub, 12);
    u16be(&mut sub, 0);
    u32be(&mut sub, 16 + 12 * chars.len() as u32);
    u32be(&mut sub, 0);
    u32be(&mut sub, chars.len() as u32);
    for (i, c) in chars.iter().enumerate() {
        u32be(&mut sub, *c);
        u32be(&mut sub, *c);
        u32be(&mut sub, i as u32 + 1);
    }
    let mut out = Vec::new();
    u16be(&mut out, 0);
    u16be(&mut out, 1);
    u16be(&mut out, 3);
    u16be(&mut out, 10);
    u32be(&mut out, 12);
    out.extend(sub);
    out
}

fn post_table() -> Vec<u8> {
    let mut t = vec![0u8; 32];
    if let Some(v) = t.get_mut(0..4) {
        v.copy_from_slice(&0x0003_0000u32.to_be_bytes());
    }
    t
}

pub fn build(spec: &Spec) -> Vec<u8> {
    let tables: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"OS/2", os2_table(spec.fstype)),
        (b"cmap", cmap_table(spec.chars)),
        (b"name", name_table(spec)),
        (b"post", post_table()),
    ];
    let mut out = Vec::new();
    u32be(&mut out, 0x0001_0000);
    u16be(&mut out, tables.len() as u16);
    out.extend_from_slice(&[0; 6]);
    let mut offset = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, data) in &tables {
        out.extend_from_slice(*tag);
        u32be(&mut out, 0);
        u32be(&mut out, offset as u32);
        u32be(&mut out, data.len() as u32);
        body.extend(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        offset = 12 + 16 * tables.len() + body.len();
    }
    out.extend(body);
    out
}

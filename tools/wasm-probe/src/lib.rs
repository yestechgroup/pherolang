//! ADR 0015 spike probe (pherolang#379): the real Phero Lang compile
//! pipeline over the `examples/support` sources held in memory, exported as
//! raw wasm functions. The `.mox` text is the input so a caller can break it
//! and watch the other surfaces reject it. No wasm-bindgen glue: the only
//! imports are chrono's (`wasmbind`, via dsntk), which `run.mjs` stubs to
//! throw, proving the compile path never calls into JavaScript.
use std::collections::BTreeMap;

use phero_driver::graph::{build, query, GraphFile, GraphIndex, GraphInputs};
use phero_driver::CompileInputs;

macro_rules! src {
    ($f:literal) => {
        include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/support/",
            $f
        ))
    };
}

fn sources(mox: &str) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    m.insert("support.mox".into(), mox.to_string());
    m.insert("support.actor".into(), src!("support.actor").into());
    m.insert("support.ddd".into(), src!("support.ddd").into());
    m.insert("support.evt".into(), src!("support.evt").into());
    m.insert("support.dmn".into(), src!("support.dmn").into());
    m.insert("support.cmmn".into(), src!("support.cmmn").into());
    m.insert(
        "tables/refund-authority.md".into(),
        src!("tables/refund-authority.md").into(),
    );
    m
}

fn norm(p: &str) -> String {
    p.trim_start_matches("./").to_string()
}

fn diags<D: std::fmt::Debug>(out: &mut Vec<String>, file: &str, ds: impl IntoIterator<Item = D>) {
    for d in ds {
        out.push(format!("{file}: {d:?}"));
    }
}

pub fn run(mox: &str) -> String {
    let files = sources(mox);
    let mut problems = Vec::new();
    let domains = vec![("support.mox".to_string(), mox.to_string())];

    let c = phero_driver::compile_str("support.mox", mox, &phero_driver::DomainImports::default());
    diags(
        &mut problems,
        "support.mox",
        c.diagnostics.iter().map(|d| (&d.code, &d.message)),
    );
    let domain = c.model;

    let a = phero_driver::compile_actors_str(
        "support.actor",
        &files["support.actor"],
        &CompileInputs::from_domains(&domains),
    );
    diags(
        &mut problems,
        "support.actor",
        a.diagnostics.iter().map(|(f, d)| (f, &d.code, &d.message)),
    );

    let e = phero_driver::compile_evt_str(
        "support.evt",
        &files["support.evt"],
        &CompileInputs::from_domains(&domains),
    );
    diags(
        &mut problems,
        "support.evt",
        e.diagnostics.iter().map(|(f, d)| (f, &d.code, &d.message)),
    );

    let mut dmn_inputs = CompileInputs::from_domains(&domains).with_tables(vec![(
        "./tables/refund-authority.md".into(),
        files["tables/refund-authority.md"].clone(),
    )]);
    if let Some(ev) = e.model.clone() {
        dmn_inputs = dmn_inputs.with_events(vec![("support.evt".into(), ev)]);
    }
    let dm = phero_driver::compile_dmn_str("support.dmn", &files["support.dmn"], &dmn_inputs);
    diags(
        &mut problems,
        "support.dmn",
        dm.diagnostics.iter().map(|(f, d)| (f, &d.code, &d.message)),
    );

    let mut fetch = |p: &str| files.get(&norm(p)).cloned();
    let ddd_inputs = phero_driver::project::gather_ddd_app_imports(
        "support.ddd",
        &files["support.ddd"],
        &mut fetch,
    )
    .with_companions(CompileInputs::from_domains(&domains), &mut fetch);
    let dd = phero_driver::compile_ddd_str("support.ddd", &files["support.ddd"], &ddd_inputs);
    diags(
        &mut problems,
        "support.ddd",
        dd.diagnostics.iter().map(|(f, d)| (f, &d.code, &d.message)),
    );

    let mut gi = GraphInputs::default();
    let gf = |d: &str, imports: &[&str]| {
        (
            d.to_string(),
            d.to_string(),
            imports.iter().map(|s| s.to_string()).collect::<Vec<_>>(),
        )
    };
    if let Some(m) = domain {
        let (a1, b, c1) = gf("support.mox", &[]);
        gi.domains.push(GraphFile::new(a1, b, c1, m));
    }
    if let Some(m) = a.model {
        let (a1, b, c1) = gf("support.actor", &["support.mox"]);
        gi.actors.push(GraphFile::new(a1, b, c1, m));
    }
    if let Some(m) = e.model {
        let (a1, b, c1) = gf("support.evt", &["support.mox"]);
        gi.events.push(GraphFile::new(a1, b, c1, m));
    }
    if let Some(m) = dm.model {
        let (a1, b, c1) = gf("support.dmn", &["support.mox", "support.evt"]);
        gi.decisions.push(GraphFile::new(a1, b, c1, m));
    }
    if let Some(m) = dd.model {
        let (a1, b, c1) = gf("support.ddd", &["support.mox"]);
        gi.designs.push(GraphFile::new(a1, b, c1, m));
    }
    let graph = build(&gi);
    let index = GraphIndex::new(&graph);
    let affected = query::affected_by(
        &index,
        "class:support.mox#nz.example.support.Ticket",
        &[],
        query::ClosureDirection::Dependents,
    )
    .ok()
    .and_then(|q| serde_json::to_value(&q).ok())
    .and_then(|v| v.get("results").and_then(|r| r.as_array()).map(|a| a.len()))
    .unwrap_or(0);
    serde_json::json!({
        "problems": problems,
        "graphNodes": graph.nodes.len(),
        "graphEdges": graph.edges.len(),
        "affectedByTicket": affected,
    })
    .to_string()
}

static mut OUT: Vec<u8> = Vec::new();

#[no_mangle]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    let mut v = Vec::<u8>::with_capacity(len);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

/// # Safety
/// `ptr`/`len` must come from `alloc` and hold UTF-8.
#[no_mangle]
pub unsafe extern "C" fn run_mox(ptr: *mut u8, len: usize) -> usize {
    let bytes = Vec::from_raw_parts(ptr, len, len);
    let mox = String::from_utf8(bytes).unwrap_or_default();
    let out = run(&mox).into_bytes();
    let n = out.len();
    OUT = out;
    n
}

#[no_mangle]
pub extern "C" fn out_ptr() -> *const u8 {
    unsafe { (*std::ptr::addr_of!(OUT)).as_ptr() }
}

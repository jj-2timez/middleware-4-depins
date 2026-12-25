use std::{env, fs, path::Path, rc::Rc};

use indradb::util::extract_vertex_properties;
use indradb::{
    AllVertexQuery, BulkInsertItem, Database, Identifier, Json, MemoryDatastore, QueryExt, Vertex,
    VertexWithPropertyValueQuery, ijson,
};
use near_kit::standards::{NftToken, StorageBalanceBounds};
use near_kit::{Near, NearToken};
use plait::{ToHtml, component, html};
use pliego_css::pc;
use thrash::prelude::*;

const PLIEGO_CSS: &str = include_str!(concat!(env!("OUT_DIR"), "/pliego.css"));

type AppResult = Result<Response, Response>;
type Db = Rc<Database<MemoryDatastore>>;

// ── IndraDB middleware & configuration store ──

fn id(s: &str) -> Identifier { Identifier::new(s).expect("valid identifier") }
fn env_var(k: &str) -> Option<String> { env::var(k).ok().filter(|v| !v.trim().is_empty()) }
fn key_query(key: &str) -> VertexWithPropertyValueQuery { VertexWithPropertyValueQuery::new(id("k"), ijson!(key)) }

fn open_db() -> Db {
    let store = MemoryDatastore::new_db();
    let _ = store.index_property(id("k"));
    if let Some(p) = env_var("INDRADB_PATH").filter(|p| Path::new(p).exists())
        && let Ok(bytes) = fs::read(&p)
        && let Ok(entries) = serde_json::from_slice::<Vec<Json>>(&bytes)
    {
        let mut batch = Vec::with_capacity(entries.len() * 3);
        for item in entries {
            if let (Some(kind), Some(key), Some(cfg)) = (
                item["kind"].as_str(),
                item["k"].as_str(),
                item.get("cfg").cloned(),
            ) {
                let v = Vertex::new(id(kind));
                batch.push(BulkInsertItem::Vertex(v.clone()));
                batch.push(BulkInsertItem::VertexProperty(v.id, id("k"), ijson!(key)));
                batch.push(BulkInsertItem::VertexProperty(v.id, id("cfg"), Json::new(cfg)));
            }
        }
        let _ = store.bulk_insert(batch);
    }
    Rc::new(store)
}

fn sync_db(store: &Database<MemoryDatastore>) {
    let Some(path) = env_var("INDRADB_PATH") else { return };
    let Ok(q) = AllVertexQuery.properties() else { return };
    let Some(vps) = store.get(q).ok().and_then(extract_vertex_properties) else { return };
    let entries: Vec<Json> = vps
        .into_iter()
        .filter_map(|vp| {
            let k = vp.props.iter().find(|p| p.name == id("k"))?.value.clone();
            let cfg = vp.props.iter().find(|p| p.name == id("cfg"))?.value.clone();
            Some(ijson!({ "kind": vp.vertex.t.as_str(), "k": k, "cfg": cfg }))
        })
        .collect();
    if let Ok(bytes) = serde_json::to_vec(&entries) {
        let tmp = format!("{path}.tmp");
        if fs::write(&tmp, &bytes).is_ok() && fs::rename(&tmp, &path).is_err() {
            let _ = fs::write(&path, &bytes);
            let _ = fs::remove_file(&tmp);
        }
    }
}

async fn indradb(mut req: Request, next: Next) -> Response {
    thread_local! { static DB: Db = open_db(); }
    req.set_ext(DB.with(Rc::clone));
    next.run(req).await
}

fn db(req: &Request) -> &Db {
    req.ext::<Db>().expect("indradb middleware attached")
}

fn get_cfg(req: &Request, key: &str) -> Option<Json> {
    let q = key_query(key).properties().ok()?.name(id("cfg"));
    extract_vertex_properties(db(req).get(q).ok()?)?.into_iter().flat_map(|vp| vp.props).next().map(|p| p.value)
}

fn set_cfg(req: &Request, kind: &str, key: &str, val: &Json) -> Result<(), String> {
    let store = db(req);
    let _ = store.delete(key_query(key));
    let v = Vertex::new(id(kind));
    store
        .bulk_insert(vec![
            BulkInsertItem::Vertex(v.clone()),
            BulkInsertItem::VertexProperty(v.id, id("k"), ijson!(key)),
            BulkInsertItem::VertexProperty(v.id, id("cfg"), val.clone()),
        ])
        .map_err(|e| e.to_string())?;
    sync_db(store);
    Ok(())
}

fn del_cfg(req: &Request, key: &str) {
    let store = db(req);
    let _ = store.delete(key_query(key));
    sync_db(store);
}

fn contract_id(req: &Request) -> String {
    let cfg = get_cfg(req, "app").unwrap_or_else(|| {
        let init = ijson!({
            "contract_id": env_var("NEAR_CONTRACT_ID").unwrap_or_else(|| "registry.testnet".into()),
        });
        let _ = set_cfg(req, "app_config", "app", &init);
        init
    });
    cfg["contract_id"].as_str().unwrap_or("registry.testnet").to_string()
}

fn required<'a>(val: Option<&'a str>, msg: &str) -> Result<&'a str, Response> {
    val.map(str::trim).filter(|s| !s.is_empty()).ok_or_else(|| flash("err", msg))
}

fn device_cfg(req: &Request) -> Json {
    ijson!({
        "firmware": req.form("firmware").map(str::trim).unwrap_or("v1.0.0"),
        "endpoint": req.form("endpoint").map(str::trim).unwrap_or(""),
        "location": req.form("location").map(str::trim).unwrap_or(""),
    })
}

// ── HTTP helpers ──

fn parse_near(raw: &str) -> Result<NearToken, Response> {
    let s = raw.trim();
    if s.is_empty() || s == "0" { return Ok(NearToken::from_yoctonear(0)); }
    let norm = if s.bytes().all(|b| b.is_ascii_digit() || b == b'.') { format!("{s} NEAR") } else { s.into() };
    norm.parse::<NearToken>().map_err(|e| flash("err", &format!("Invalid NEAR amount `{s}`: {e}")))
}

fn flash(key: &str, msg: &str) -> Response {
    let mut enc = String::with_capacity(msg.len());
    for b in msg.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => enc.push(b as char),
            b' ' => enc.push('+'),
            _ => enc.push_str(&format!("%{b:02X}")),
        }
    }
    Response::redirect(format!("/?{key}={enc}"))
}

// ── Plait components with PliegoCSS pc! styles ──

component! {
    fn Page(contract: &str, network: &str, signer: Option<&str>) {
        #doctype
        html(lang: "en") {
            head {
                meta(charset: "utf-8");
                meta(name: "viewport", content: "width=device-width, initial-scale=1");
                title { "DePIN IoT Device Registry" }
                link(rel: "stylesheet", href: "/styles.css");
            }
            body(class: pc!("min-h-[100vh] bg-canvas text-ink font-sans antialiased").class_name()) {
                header(class: pc!("bg-surface border-b border-line").class_name()) {
                    div(class: pc!("max-w-6xl mx-auto px-4 py-4 flex flex-wrap items-center justify-between gap-4").class_name()) {
                        a(href: "/", class: pc!("text-xl font-bold tracking-tight text-ink").class_name()) {
                            "DePIN IoT Device Registry"
                        }
                        div(class: pc!("flex flex-wrap items-center gap-2").class_name()) {
                            @Badge(text: network) {}
                            @Badge(text: contract) {}
                            @Badge(text: signer.unwrap_or("read-only")) {}
                        }
                    }
                }
                main(class: pc!("max-w-6xl mx-auto px-4 py-8 flex flex-col gap-6").class_name()) { #children }
            }
        }
    }
}

component! {
    fn Badge(text: &str) {
        span(class: pc!("inline-flex items-center px-3 py-1 rounded-full bg-surface-raised border border-line text-xs font-mono text-muted").class_name()) {
            (text)
        }
    }
}

component! {
    fn Alert(is_error: bool, message: &str) {
        let cls = if *is_error {
            pc!("rounded-lg border [border-color:#fecaca] bg-[#fef2f2] px-4 py-3 text-sm [color:#991b1b]")
        } else {
            pc!("rounded-lg border [border-color:#a7f3d0] bg-[#ecfdf5] px-4 py-3 text-sm [color:#065f46]")
        };
        div(class: cls.class_name(), role: "status") { (message) }
    }
}

component! {
    fn Card(title: &str) {
        section(class: pc!("bg-surface border border-line rounded-xl p-6 shadow-sm flex flex-col gap-4").class_name()) {
            h2(class: pc!("text-lg font-semibold text-ink").class_name()) { (title) }
            #children
        }
    }
}

component! {
    fn Input(inline: bool = false) {
        let cls = if *inline {
            pc!("flex-1 min-w-[8rem] rounded-md border border-line bg-surface px-3 py-2 text-sm text-ink")
        } else {
            pc!("w-full rounded-md border border-line bg-surface px-3 py-2 text-sm text-ink")
        };
        input(type: "text", class: cls.class_name(), #attrs);
    }
}

component! {
    fn Field(label: &str, name: &str, placeholder: &str, value: &str = "", required: bool = true) {
        label(class: pc!("flex flex-col gap-1").class_name()) {
            span(class: pc!("text-xs font-semibold text-muted").class_name()) { (label) }
            @Input(; name: name, placeholder: placeholder, value: value, required?: *required) {}
        }
    }
}

component! {
    fn Button(href: Option<&str> = None, danger: bool = false, secondary: bool = false) {
        let cls = if *danger {
            pc!("inline-flex items-center justify-center rounded-md bg-[#dc2626] hover:bg-[#b91c1c] px-3 py-2 text-sm font-semibold text-white border border-transparent")
        } else if *secondary {
            pc!("inline-flex items-center justify-center rounded-md bg-surface-raised border border-line px-3 py-2 text-sm font-medium text-ink")
        } else {
            pc!("inline-flex items-center justify-center rounded-md bg-accent hover:bg-accent-strong px-4 py-2 text-sm font-semibold text-white border border-transparent")
        }.class_name();
        if let Some(href) = href {
            a(href: href, class: &cls, #attrs) { #children }
        } else {
            button(type: "submit", class: &cls, #attrs) { #children }
        }
    }
}

component! {
    fn DeviceCard(id: &str, owner: &str, title: &str, desc: &str, fw: &str, endpoint: &str, loc: &str) {
        article(class: pc!("bg-surface-raised border border-line rounded-lg p-4 flex flex-col gap-3").class_name()) {
            div(class: pc!("flex items-start justify-between gap-2").class_name()) {
                div {
                    div(class: pc!("text-base font-semibold text-ink").class_name()) { (title) }
                    span(class: pc!("font-mono text-xs text-muted").class_name()) { "ID: " (id) }
                }
                @Badge(text: owner) {}
            }
            p(class: pc!("text-sm text-muted").class_name()) { (desc) }

            form(method: "POST", action: format!("/devices/{id}/config"), class: pc!("flex flex-wrap items-center gap-2").class_name()) {
                @Input(inline: true; name: "firmware", placeholder: "firmware", value: fw) {}
                @Input(inline: true; name: "endpoint", placeholder: "mqtt://...", value: endpoint) {}
                @Input(inline: true; name: "location", placeholder: "location", value: loc) {}
                @Button(secondary: true) { "Save Config" }
            }

            div(class: pc!("flex flex-wrap items-center gap-2").class_name()) {
                form(method: "POST", action: format!("/devices/{id}/transfer"), class: pc!("flex flex-1 flex-wrap items-center gap-2").class_name()) {
                    @Input(inline: true; name: "receiver_id", placeholder: "new-owner.testnet", required) {}
                    @Button(secondary: true) { "Transfer" }
                }
                form(method: "POST", action: format!("/devices/{id}/burn")) {
                    @Button(danger: true) { "Burn" }
                }
            }
        }
    }
}

// ── Thrash endpoints ──

export!(
    endpoints! {
        GET "/health" fn health() -> Response { Response::text("ok") }

        GET "/styles.css" fn styles() -> Response {
            Response::ok(PLIEGO_CSS).content_type("text/css; charset=utf-8")
        }

        GET "/" async fn dashboard(req: Request) -> Response {
            let contract_id = contract_id(&req);
            let near = match Near::from_env() {
                Ok(n) => n,
                Err(e) => return Response::internal_error(e.to_string()).content_type("text/plain; charset=utf-8"),
            };
            let owner_filter = req.query("owner").unwrap_or("").trim();
            let (ok_msg, err_msg) = (req.query("ok"), req.query("err"));
            let mut rpc_err = None;
            let mut total = 0_u64;
            let mut min_storage = "0.010 NEAR".to_string();
            let mut tokens = Vec::new();

            match near.nft(&contract_id) {
                Ok(nft) => {
                    if let Ok(n) = nft.total_supply().await { total = n; }
                    if let Ok(b) = near.view::<StorageBalanceBounds>(&contract_id, "storage_balance_bounds").await {
                        min_storage = b.min.to_string();
                    }
                    let res = if owner_filter.is_empty() {
                        near.view::<Vec<NftToken>>(&contract_id, "nft_tokens").args(ijson!({ "limit": 50 })).await
                    } else {
                        nft.tokens_for_owner(owner_filter, None, Some(50)).await
                    };
                    match res {
                        Ok(list) => tokens = list,
                        Err(e) => rpc_err = Some(format!("RPC error querying `{contract_id}`: {e}")),
                    }
                }
                Err(e) => rpc_err = Some(format!("Invalid contract ID `{contract_id}`: {e}")),
            }

            let network = near.chain_id().as_str();
            let rpc_url = near.rpc_url();
            let signer = near.account_id().map(|a| a.as_str());
            let col_cls = pc!("flex flex-col gap-3").class_name();
            let grid_cls = pc!("grid grid-cols-1 lg:grid-cols-2 gap-6").class_name();

            let req_ref = &req;
            let page = html! {
                @Page(contract: &contract_id, network, signer) {
                    if let Some(m) = ok_msg { @Alert(is_error: false, message: m) {} }
                    if let Some(m) = err_msg { @Alert(is_error: true, message: m) {} }
                    if let Some(m) = rpc_err.as_deref() { @Alert(is_error: true, message: m) {} }

                    div(class: pc!("flex flex-wrap items-center gap-2").class_name()) {
                        @Badge(text: &format!("devices: {total}")) {}
                        @Badge(text: &format!("min storage: {min_storage}")) {}
                        @Badge(text: rpc_url) {}
                    }

                    div(class: &grid_cls) {
                        @Card(title: "Mint IoT Device NFT") {
                            form(method: "POST", action: "/devices/mint", class: &col_cls) {
                                @Field(label: "Device ID", name: "device_id", placeholder: "sensor-001") {}
                                @Field(label: "Owner Account", name: "owner_id", placeholder: "alice.testnet") {}
                                @Field(label: "Title", name: "title", placeholder: "Roof Sensor #1", required: false) {}
                                @Field(label: "Description", name: "description", placeholder: "LoRaWAN node", required: false) {}
                                @Field(label: "Firmware (IndraDB)", name: "firmware", placeholder: "v1.0.0", value: "v1.0.0", required: false) {}
                                @Field(label: "Endpoint (IndraDB)", name: "endpoint", placeholder: "mqtt://broker/sensor-001", required: false) {}
                                @Field(label: "Location (IndraDB)", name: "location", placeholder: "zone-a", required: false) {}
                                @Field(label: "Storage Deposit (NEAR)", name: "deposit", placeholder: "0.02", value: "0.02", required: false) {}
                                @Button() { "Mint Device" }
                            }
                        }
                        div(class: &col_cls) {
                            @Card(title: "Registry Config (IndraDB)") {
                                form(method: "POST", action: "/config", class: &col_cls) {
                                    @Field(label: "Contract ID", name: "contract_id", placeholder: "registry.testnet", value: &contract_id) {}
                                    @Button() { "Save Config" }
                                }
                            }
                            @Card(title: "NEP-145 Storage Deposit") {
                                form(method: "POST", action: "/storage/deposit", class: &col_cls) {
                                    @Field(label: "Account ID", name: "account_id", placeholder: "bob.testnet") {}
                                    @Field(label: "Deposit (NEAR)", name: "deposit", placeholder: "0.02", value: "0.02") {}
                                    @Button() { "Deposit Storage" }
                                }
                            }
                        }
                    }

                    @Card(title: "Registered IoT Devices") {
                        form(method: "GET", action: "/", class: pc!("flex flex-wrap items-center gap-2").class_name()) {
                            @Input(inline: true; name: "owner", placeholder: "Filter by owner...", value: owner_filter) {}
                            @Button() { "Filter" }
                            if !owner_filter.is_empty() {
                                @Button(href: Some("/"), secondary: true) { "Clear" }
                            }
                            @Button(href: Some("/api/devices"), secondary: true) { "JSON API" }
                        }
                        if tokens.is_empty() {
                            p(class: pc!("text-sm text-muted").class_name()) { "No devices found." }
                        } else {
                            div(class: &grid_cls) {
                                for t in &tokens {
                                    let cfg = get_cfg(req_ref, &format!("dev:{}", t.token_id)).unwrap_or_else(|| ijson!({}));
                                    let title = t.metadata.as_ref().and_then(|m| m.title.as_deref()).unwrap_or(&t.token_id);
                                    let desc = t.metadata.as_ref().and_then(|m| m.description.as_deref()).unwrap_or("No description");
                                    @DeviceCard(
                                        id: &t.token_id,
                                        owner: &t.owner_id,
                                        title,
                                        desc,
                                        fw: cfg["firmware"].as_str().unwrap_or("v1.0.0"),
                                        endpoint: cfg["endpoint"].as_str().unwrap_or(""),
                                        loc: cfg["location"].as_str().unwrap_or(""),
                                    ) {}
                                }
                            }
                        }
                    }
                }
            };
            Response::html(String::from(page.to_html()))
        }

        POST "/config" fn save_app_config(req: Request) -> AppResult {
            let contract_id = required(req.form("contract_id"), "contract_id is required")?;
            set_cfg(&req, "app_config", "app", &ijson!({ "contract_id": contract_id }))
                .map_err(|e| flash("err", &e))?;
            Ok(flash("ok", "Saved registry config in IndraDB"))
        }

        POST "/devices/mint" async fn mint_device(req: Request) -> AppResult {
            let near = Near::from_env().map_err(|e| flash("err", &e.to_string()))?;
            near.account_id().ok_or_else(|| flash("err", "Set NEAR_ACCOUNT_ID and NEAR_PRIVATE_KEY to sign"))?;
            let contract_id = contract_id(&req);
            let device_id = required(req.form("device_id"), "device_id and owner_id required")?;
            let owner_id = required(req.form("owner_id"), "device_id and owner_id required")?;
            let title = req.form("title").map(str::trim).filter(|s| !s.is_empty()).unwrap_or(device_id);
            let deposit = parse_near(req.form("deposit").unwrap_or("0.02"))?;

            near.call(&contract_id, "mint_device")
                .args(ijson!({
                    "device_id": device_id,
                    "owner_id": owner_id,
                    "metadata": { "title": title, "description": req.form("description").map(str::trim).unwrap_or("") },
                }))
                .gas("50 Tgas")
                .deposit(deposit)
                .await
                .map_err(|e| flash("err", &format!("mint_device failed: {e}")))?;

            let _ = set_cfg(&req, "iot_device", &format!("dev:{device_id}"), &device_cfg(&req));
            Ok(flash("ok", &format!("Minted `{device_id}` and saved config in IndraDB")))
        }

        POST "/devices/:id/config" fn save_device_config(req: Request) -> AppResult {
            let dev_id = required(req.param("id"), "Missing device ID")?;
            set_cfg(&req, "iot_device", &format!("dev:{dev_id}"), &device_cfg(&req))
                .map_err(|e| flash("err", &e))?;
            Ok(flash("ok", &format!("Saved IndraDB config for `{dev_id}`")))
        }

        POST "/devices/:id/transfer" async fn transfer_device(req: Request) -> AppResult {
            let near = Near::from_env().map_err(|e| flash("err", &e.to_string()))?;
            near.account_id().ok_or_else(|| flash("err", "Set NEAR_ACCOUNT_ID and NEAR_PRIVATE_KEY to sign"))?;
            let contract_id = contract_id(&req);
            let dev_id = required(req.param("id"), "Missing device ID")?;
            let receiver = required(req.form("receiver_id"), "receiver_id is required")?;
            near.nft(&contract_id)
                .map_err(|e| flash("err", &e.to_string()))?
                .transfer(receiver, dev_id)
                .await
                .map_err(|e| flash("err", &format!("nft_transfer failed: {e}")))?;
            Ok(flash("ok", &format!("Transferred `{dev_id}` to `{receiver}`")))
        }

        POST "/devices/:id/burn" async fn burn_device(req: Request) -> AppResult {
            let near = Near::from_env().map_err(|e| flash("err", &e.to_string()))?;
            near.account_id().ok_or_else(|| flash("err", "Set NEAR_ACCOUNT_ID and NEAR_PRIVATE_KEY to sign"))?;
            let contract_id = contract_id(&req);
            let dev_id = required(req.param("id"), "Missing device ID")?;
            near.call(&contract_id, "burn_device")
                .args(ijson!({ "device_id": dev_id }))
                .gas("30 Tgas")
                .await
                .map_err(|e| flash("err", &format!("burn_device failed: {e}")))?;
            del_cfg(&req, &format!("dev:{dev_id}"));
            Ok(flash("ok", &format!("Burned `{dev_id}` and removed IndraDB config")))
        }

        POST "/storage/deposit" async fn storage_deposit(req: Request) -> AppResult {
            let near = Near::from_env().map_err(|e| flash("err", &e.to_string()))?;
            near.account_id().ok_or_else(|| flash("err", "Set NEAR_ACCOUNT_ID and NEAR_PRIVATE_KEY to sign"))?;
            let contract_id = contract_id(&req);
            let account_id = required(req.form("account_id"), "account_id is required")?;
            let deposit = parse_near(req.form("deposit").unwrap_or("0.02"))?;
            near.call(&contract_id, "storage_deposit")
                .args(ijson!({ "account_id": account_id }))
                .gas("30 Tgas")
                .deposit(deposit)
                .await
                .map_err(|e| flash("err", &format!("storage_deposit failed: {e}")))?;
            Ok(flash("ok", &format!("Deposited storage for `{account_id}`")))
        }

        GET "/api/devices" async fn api_devices(req: Request) -> Response {
            let near = match Near::from_env() {
                Ok(n) => n,
                Err(e) => return Response::internal_error(e.to_string()),
            };
            let contract_id = contract_id(&req);
            let owner = req.query("owner").unwrap_or("").trim();
            let res = if owner.is_empty() {
                near.view::<Vec<NftToken>>(&contract_id, "nft_tokens").args(ijson!({ "limit": 50 })).await
            } else {
                match near.nft(&contract_id) {
                    Ok(nft) => nft.tokens_for_owner(owner, None, Some(50)).await,
                    Err(e) => Err(e),
                }
            };
            match res {
                Ok(tokens) => {
                    let items: Vec<Json> = tokens
                        .into_iter()
                        .map(|t| {
                            let cfg = get_cfg(&req, &format!("dev:{}", t.token_id));
                            ijson!({ "device_id": t.token_id, "owner_id": t.owner_id, "config": cfg })
                        })
                        .collect();
                    Response::json(&ijson!({ "devices": items }))
                }
                Err(e) => Response::new(502, format!("RPC error: {e}")),
            }
        }
    }
    .middleware(indradb)
);

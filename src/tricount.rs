// Inspired by tricount-downloader by MrNachoX
// https://github.com/MrNachoX/tricount-downloader
// Write/push support inspired by tricount-api by elrandar
// https://github.com/elrandar/tricount-api

use anyhow::{Context, Result};
use rsa::RsaPublicKey;
use rsa::pkcs1::EncodeRsaPublicKey;

use crate::db::ExpenseRow;
use crate::expense::Participant;

const BASE_URL: &str = "https://api.tricount.bunq.com";
const USER_AGENT: &str = "com.bunq.tricount.android:RELEASE:7.0.7:3174:ANDROID:13:C";

pub struct TricountClient {
    client: reqwest::Client,
    auth_token: String,
    user_id: i64,
    app_id: String,
}

impl TricountClient {
    pub async fn new() -> Result<Self> {
        let app_installation_id = uuid::Uuid::new_v4().to_string();

        let mut rng = rsa::rand_core::OsRng;
        let private_key = rsa::RsaPrivateKey::new(&mut rng, 2048)
            .context("Failed to generate RSA key")?;
        let public_key = RsaPublicKey::from(&private_key);
        let public_key_pem = public_key
            .to_pkcs1_pem(rsa::pkcs1::LineEnding::LF)
            .context("Failed to encode public key")?;

        let client = reqwest::Client::new();

        let auth_payload = serde_json::json!({
            "app_installation_uuid": app_installation_id,
            "client_public_key": public_key_pem,
            "device_description": "Android"
        });

        let resp: serde_json::Value = client
            .post(format!("{}/v1/session-registry-installation", BASE_URL))
            .header("User-Agent", USER_AGENT)
            .header("app-id", &app_installation_id)
            .header("X-Bunq-Client-Request-Id", "049bfcdf-6ae4-4cee-af7b-45da31ea85d0")
            .json(&auth_payload)
            .send()
            .await
            .context("Failed to authenticate with Tricount")?
            .error_for_status()
            .context("Tricount auth error")?
            .json()
            .await?;

        let response_items = resp["Response"]
            .as_array()
            .context("Unexpected auth response")?;

        let auth_token = response_items
            .iter()
            .find_map(|item| item["Token"]["token"].as_str())
            .context("No auth token in response")?
            .to_string();

        let user_id = response_items
            .iter()
            .find_map(|item| item["UserPerson"]["id"].as_i64())
            .context("No user ID in response")?;

        Ok(Self {
            client,
            auth_token,
            user_id,
            app_id: app_installation_id,
        })
    }

    fn auth_headers(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        builder
            .header("User-Agent", USER_AGENT)
            .header("X-Bunq-Client-Authentication", &self.auth_token)
            .header("app-id", &self.app_id)
            .header("X-Bunq-Client-Request-Id", uuid::Uuid::new_v4().to_string())
    }

    /// Fetch the raw registry JSON for a public token.
    async fn fetch_raw(&self, tricount_key: &str) -> Result<serde_json::Value> {
        let url = format!(
            "{}/v1/user/{}/registry?public_identifier_token={}",
            BASE_URL, self.user_id, tricount_key
        );

        let response = self
            .auth_headers(self.client.get(&url))
            .send()
            .await
            .context("Failed to fetch Tricount data")?;

        if !response.status().is_success() {
            let status = response.status();
            anyhow::bail!("Tricount API error ({}). Check that the link/key is valid.", status);
        }

        response.json().await.context("Failed to parse response")
    }

    /// Fetch and parse the full registry (public read flow, no session join).
    pub async fn fetch_registry(&self, tricount_key: &str) -> Result<RemoteRegistry> {
        let raw = self.fetch_raw(tricount_key).await?;
        parse_registry(&raw)
    }

    /// Join the registry into this session so writes (POST/DELETE/PUT on
    /// /registry-entry) are allowed. Returns the full registry. This must be
    /// called before any write operation — the public GET flow used by
    /// `fetch_registry` does NOT grant write access.
    pub async fn sync_registry(&self, tricount_key: &str) -> Result<RemoteRegistry> {
        let url = format!(
            "{}/v1/user/{}/registry-synchronization",
            BASE_URL, self.user_id
        );

        let payload = serde_json::json!({
            "all_registry_active": [{"public_identifier_token": tricount_key}],
            "all_registry_archived": [],
            "all_registry_deleted": [],
        });

        if std::env::var("LED_DEBUG").is_ok() {
            eprintln!("[debug] POST {}", url);
            eprintln!(
                "[debug] sync payload: {}",
                serde_json::to_string(&payload).unwrap_or_default()
            );
        }

        let resp = self
            .auth_headers(self.client.post(&url))
            .json(&payload)
            .send()
            .await
            .context("Failed to sync Tricount registry")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("Tricount sync error ({}): {}", status, body);
        }

        let sync_data: serde_json::Value =
            resp.json().await.context("Failed to parse sync response")?;

        if std::env::var("LED_DEBUG").is_ok()
            && let Ok(s) = serde_json::to_string_pretty(&sync_data)
        {
            let preview: String = s.chars().take(500).collect();
            eprintln!("[debug] sync response (first 500 chars):\n{}", preview);
        }

        // The sync response wraps the registry under
        //   Response[*].RegistrySynchronization.all_registry_active[*]
        let found_registry = sync_data["Response"]
            .as_array()
            .and_then(|items| {
                items.iter().find_map(|item| {
                    item["RegistrySynchronization"]["all_registry_active"]
                        .as_array()
                        .and_then(|arr| {
                            arr.iter().find(|r| {
                                r["public_identifier_token"].as_str() == Some(tricount_key)
                            })
                        })
                        .cloned()
                })
            })
            .context("sync response did not contain the requested registry")?;

        // Build a synthetic fetch-style envelope so we can reuse parse_registry.
        let envelope = serde_json::json!({
            "Response": [{ "Registry": found_registry }],
        });
        parse_registry(&envelope)
    }

    /// POST a new registry entry. Returns the integer entry ID assigned by Tricount.
    pub async fn create_entry(
        &self,
        registry_id: i64,
        payload: &serde_json::Value,
    ) -> Result<i64> {
        let url = format!(
            "{}/v1/user/{}/registry/{}/registry-entry",
            BASE_URL, self.user_id, registry_id
        );

        if std::env::var("LED_DEBUG").is_ok() {
            eprintln!("[debug] POST {}", url);
            eprintln!("[debug] payload: {}", serde_json::to_string_pretty(payload).unwrap_or_default());
        }

        let resp = self
            .auth_headers(self.client.post(&url))
            .json(payload)
            .send()
            .await
            .context("Failed to create Tricount entry")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("Tricount create error ({}): {}", status, body);
        }

        let body: serde_json::Value = resp.json().await.context("Failed to parse create response")?;

        body["Response"]
            .as_array()
            .and_then(|items| items.iter().find_map(|i| i["Id"]["id"].as_i64()))
            .context("No ID in create response")
    }

    /// DELETE an entry by its integer ID.
    pub async fn delete_entry(&self, registry_id: i64, entry_id: i64) -> Result<()> {
        let url = format!(
            "{}/v1/user/{}/registry/{}/registry-entry/{}",
            BASE_URL, self.user_id, registry_id, entry_id
        );

        if std::env::var("LED_DEBUG").is_ok() {
            eprintln!("[debug] DELETE {}", url);
        }

        let resp = self
            .auth_headers(self.client.delete(&url))
            .send()
            .await
            .context("Failed to delete Tricount entry")?;

        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            anyhow::bail!("Tricount delete error ({}): {}", status, body);
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct RemoteMember {
    pub uuid: String,
    pub display_name: String,
}

#[derive(Debug, Clone)]
pub struct RemoteEntry {
    pub id: i64,
    pub description: String,
    pub amount: f64,
    pub currency: String,
    pub date: String,
    pub payer_name: String,
}

#[derive(Debug)]
pub struct RemoteRegistry {
    pub id: i64,
    pub title: String,
    pub currency: String,
    pub members: Vec<RemoteMember>,
    pub entries: Vec<RemoteEntry>,
}

impl RemoteRegistry {
    /// Find a member by fuzzy (lowercase, trimmed) name match.
    pub fn find_member(&self, name: &str) -> Option<&RemoteMember> {
        let needle = name.trim().to_lowercase();
        self.members
            .iter()
            .find(|m| m.display_name.trim().to_lowercase() == needle)
    }
}

/// Parse the raw registry JSON into structured form.
fn parse_registry(data: &serde_json::Value) -> Result<RemoteRegistry> {
    let registry = &data["Response"][0]["Registry"];
    let id = registry["id"]
        .as_i64()
        .context("No registry id in response")?;
    let title = registry["title"]
        .as_str()
        .unwrap_or("Untitled")
        .to_string();
    // Try several common paths for the Tricount currency.
    let currency = registry["currency"]
        .as_str()
        .or_else(|| registry["settings"]["currency"].as_str())
        .or_else(|| registry["money_amount_constant"]["currency"].as_str())
        .or_else(|| registry["total_amount"]["currency"].as_str())
        .unwrap_or("EUR")
        .to_string();

    if std::env::var("LED_DEBUG").is_ok() {
        eprintln!(
            "[debug] parsed registry: id={}, title={:?}, currency={}",
            id, title, currency
        );
        // Dump top-level keys so we can see what else is available.
        if let Some(obj) = registry.as_object() {
            let keys: Vec<&String> = obj.keys().collect();
            eprintln!("[debug] registry keys: {:?}", keys);
        }
    }

    // Parse memberships. Try common paths defensively.
    let mut members = Vec::new();
    let member_arrays = [
        &registry["memberships"],
        &registry["all_registry_membership"],
        &registry["all_registry_membership_non_user"],
    ];
    for arr in member_arrays {
        if let Some(list) = arr.as_array() {
            for m in list {
                let non_user = &m["RegistryMembershipNonUser"];
                if let (Some(uuid), Some(name)) = (
                    non_user["uuid"].as_str(),
                    non_user["alias"]["display_name"].as_str(),
                ) && !members.iter().any(|x: &RemoteMember| x.uuid == uuid)
                {
                    members.push(RemoteMember {
                        uuid: uuid.to_string(),
                        display_name: name.to_string(),
                    });
                }
            }
        }
    }

    // Fall back to scanning entries for memberships if the top-level lists were empty.
    let entries_json = registry["all_registry_entry"].as_array();
    if members.is_empty()
        && let Some(entries) = entries_json
    {
        for entry in entries {
            let tx = &entry["RegistryEntry"];
            let cands = [&tx["membership_owned"]["RegistryMembershipNonUser"]];
            for c in cands {
                if let (Some(uuid), Some(name)) = (
                    c["uuid"].as_str(),
                    c["alias"]["display_name"].as_str(),
                ) && !members.iter().any(|x: &RemoteMember| x.uuid == uuid)
                {
                    members.push(RemoteMember {
                        uuid: uuid.to_string(),
                        display_name: name.to_string(),
                    });
                }
            }
            if let Some(allocs) = tx["allocations"].as_array() {
                for a in allocs {
                    let m = &a["membership"]["RegistryMembershipNonUser"];
                    if let (Some(uuid), Some(name)) = (
                        m["uuid"].as_str(),
                        m["alias"]["display_name"].as_str(),
                    ) && !members.iter().any(|x: &RemoteMember| x.uuid == uuid)
                    {
                        members.push(RemoteMember {
                            uuid: uuid.to_string(),
                            display_name: name.to_string(),
                        });
                    }
                }
            }
        }
    }

    // Parse entries.
    let mut entries = Vec::new();
    if let Some(list) = entries_json {
        for entry in list {
            let tx = &entry["RegistryEntry"];
            if tx["type_transaction"].as_str().unwrap_or("") != "NORMAL" {
                continue;
            }

            let eid = match tx["id"].as_i64() {
                Some(id) => id,
                None => continue,
            };
            let payer_name = tx["membership_owned"]["RegistryMembershipNonUser"]["alias"]
                ["display_name"]
                .as_str()
                .unwrap_or("unknown")
                .to_string();
            let amount = tx["amount"]["value"]
                .as_str()
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0)
                .abs();
            if amount <= 0.0 {
                continue;
            }
            let currency = tx["amount"]["currency"]
                .as_str()
                .unwrap_or("EUR")
                .to_string();
            let description = tx
                .get("description")
                .and_then(|d| d.as_str())
                .unwrap_or("")
                .to_string();
            let date_raw = tx["date"].as_str().unwrap_or("");
            let date = if date_raw.len() >= 10 {
                date_raw[..10].to_string()
            } else {
                date_raw.to_string()
            };

            entries.push(RemoteEntry {
                id: eid,
                description,
                amount,
                currency,
                date,
                payer_name,
            });
        }
    }

    entries.sort_by(|a, b| a.date.cmp(&b.date));

    Ok(RemoteRegistry {
        id,
        title,
        currency,
        members,
        entries,
    })
}

/// Extract the share token from a full URL or pass through a bare key.
fn extract_key(key: &str) -> &str {
    if key.contains('/') {
        key.rsplit('/').next().unwrap_or(key)
    } else {
        key
    }
}

/// Convert parsed Tricount entries to LED import-format lines.
fn entries_to_led_lines(entries: &[RemoteEntry], raw: &serde_json::Value) -> Vec<String> {
    // We need per-entry allocations which aren't on RemoteEntry, so re-walk raw.
    let empty: Vec<serde_json::Value> = Vec::new();
    let list = raw["Response"][0]["Registry"]["all_registry_entry"]
        .as_array()
        .unwrap_or(&empty);
    let mut lines = Vec::new();

    for entry in list {
        let tx = &entry["RegistryEntry"];
        if tx["type_transaction"].as_str().unwrap_or("") != "NORMAL" {
            continue;
        }
        let payer = tx["membership_owned"]["RegistryMembershipNonUser"]["alias"]["display_name"]
            .as_str()
            .unwrap_or("unknown")
            .to_lowercase();
        let amount = tx["amount"]["value"]
            .as_str()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
            .abs();
        if amount <= 0.0 {
            continue;
        }
        let currency = tx["amount"]["currency"].as_str().unwrap_or("EUR").to_string();
        let description = tx
            .get("description")
            .and_then(|d| d.as_str())
            .unwrap_or("")
            .to_string();
        let date_raw = tx["date"].as_str().unwrap_or("");
        let date = if date_raw.len() >= 10 {
            date_raw[..10].to_string()
        } else {
            date_raw.to_string()
        };

        let mut parts = vec![payer.clone()];
        if let Some(allocs) = tx["allocations"].as_array() {
            for alloc in allocs {
                let name = alloc["membership"]["RegistryMembershipNonUser"]["alias"]
                    ["display_name"]
                    .as_str()
                    .unwrap_or("unknown")
                    .to_lowercase();
                if name == payer {
                    continue;
                }
                let share = alloc["amount"]["value"]
                    .as_str()
                    .and_then(|v| v.parse::<f64>().ok())
                    .unwrap_or(0.0)
                    .abs();
                if share == 0.0 {
                    parts.push(format!("{}:0", name));
                } else {
                    parts.push(format!("{}:{}", name, share));
                }
            }
        }

        parts.push(format!("{}", amount));
        parts.push(currency);

        let label = if description.is_empty() {
            "expense".to_string()
        } else if description.contains(' ') {
            format!("\"{}\"", description)
        } else {
            description.clone()
        };
        parts.push(label);

        if !date.is_empty() {
            parts.push(date);
        }

        lines.push(parts.join(" "));
    }

    // Sort lines by date to mirror the entry order.
    let mut indexed: Vec<(String, usize)> = lines
        .into_iter()
        .enumerate()
        .map(|(i, l)| (l, i))
        .collect();
    indexed.sort_by(|a, b| {
        let da = entries.get(a.1).map(|e| e.date.as_str()).unwrap_or("");
        let db = entries.get(b.1).map(|e| e.date.as_str()).unwrap_or("");
        da.cmp(db)
    });
    indexed.into_iter().map(|(l, _)| l).collect()
}

/// Pull a Tricount into LED import-format lines.
pub async fn pull_tricount(key: &str) -> Result<Vec<String>> {
    let token = extract_key(key);

    eprintln!("Authenticating with Tricount...");
    let client = TricountClient::new().await?;

    eprintln!("Fetching expenses...");
    let raw = client.fetch_raw(token).await?;
    let registry = parse_registry(&raw)?;
    eprintln!(
        "Found {} expenses in \"{}\"",
        registry.entries.len(),
        registry.title
    );

    Ok(entries_to_led_lines(&registry.entries, &raw))
}

/// List remote entries with their integer IDs (for later rm).
pub async fn list_remote(key: &str) -> Result<(String, String, Vec<RemoteEntry>)> {
    let token = extract_key(key);
    eprintln!("Authenticating with Tricount...");
    let client = TricountClient::new().await?;
    eprintln!("Fetching entries...");
    let registry = client.fetch_registry(token).await?;
    Ok((registry.title, registry.currency, registry.entries))
}

/// Delete a remote entry by integer ID.
pub async fn delete_remote(key: &str, entry_id: i64) -> Result<()> {
    let token = extract_key(key);
    eprintln!("Authenticating with Tricount...");
    let client = TricountClient::new().await?;
    eprintln!("Joining registry for write access...");
    let registry = client.sync_registry(token).await?;
    client.delete_entry(registry.id, entry_id).await
}

/// Result of a push operation.
pub struct PushReport {
    pub pushed: Vec<i64>,
    pub skipped: Vec<(i64, String)>, // (led_id, reason)
}

/// Push local LED expenses to a Tricount. Each LED expense becomes one new
/// Tricount entry. Name matching is lowercase+trimmed. Fails fast if a
/// participant can't be matched to a remote member.
pub async fn push_expenses(key: &str, expenses: &[ExpenseRow]) -> Result<PushReport> {
    let token = extract_key(key);
    eprintln!("Authenticating with Tricount...");
    let client = TricountClient::new().await?;
    eprintln!("Joining registry for write access...");
    let registry = client.sync_registry(token).await?;

    let mut pushed = Vec::new();
    let mut skipped = Vec::new();

    for row in expenses {
        match build_entry_payload(&registry, row) {
            Ok(payload) => match client.create_entry(registry.id, &payload).await {
                Ok(new_id) => {
                    pushed.push(new_id);
                    eprintln!("  ✓ Pushed [{}] {} → tricount #{}", row.id, row.label, new_id);
                }
                Err(e) => {
                    skipped.push((row.id, format!("create failed: {}", e)));
                    eprintln!("  ✗ [{}] {}: {}", row.id, row.label, e);
                }
            },
            Err(e) => {
                skipped.push((row.id, e.to_string()));
                eprintln!("  ✗ [{}] {}: {}", row.id, row.label, e);
            }
        }
    }

    Ok(PushReport { pushed, skipped })
}

/// Build the POST payload for a single LED expense.
fn build_entry_payload(
    registry: &RemoteRegistry,
    row: &ExpenseRow,
) -> Result<serde_json::Value> {
    if row.currency.to_uppercase() != registry.currency.to_uppercase() {
        anyhow::bail!(
            "currency mismatch: local {} vs tricount {}",
            row.currency,
            registry.currency
        );
    }

    let payer_member = registry
        .find_member(&row.payer)
        .with_context(|| {
            format!(
                "payer \"{}\" not a Tricount member (available: {})",
                row.payer,
                registry
                    .members
                    .iter()
                    .map(|m| m.display_name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?
        .clone();

    let participants: Vec<Participant> =
        serde_json::from_str(&row.participants_json).context("Bad participants JSON")?;

    // Reconstruct an Expense to use its share math.
    let expense = crate::expense::Expense {
        payer: row.payer.clone(),
        participants,
        amount: row.amount,
        currency: row.currency.clone(),
        label: row.label.clone(),
        timestamp: None,
    };
    let shares = expense.shares();

    let mut allocations = Vec::new();
    for (name, share) in &shares {
        let member = registry.find_member(name).with_context(|| {
            format!(
                "participant \"{}\" not a Tricount member (available: {})",
                name,
                registry
                    .members
                    .iter()
                    .map(|m| m.display_name.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })?;
        allocations.push(serde_json::json!({
            "membership_uuid": member.uuid,
            "amount": {
                "value": format!("{:.2}", -share),
                "currency": registry.currency,
            },
            "type": "AMOUNT",
        }));
    }

    // Format date like "2026-03-30 14:30:00.000000" using created_at if present.
    let date_str = if row.created_at.len() >= 16 {
        format!("{}.000000", &row.created_at[..19.min(row.created_at.len())])
    } else {
        chrono_like_now()
    };

    let payload = serde_json::json!({
        "uuid": uuid::Uuid::new_v4().to_string(),
        "description": row.label,
        "amount": {
            "value": format!("{:.2}", -row.amount),
            "currency": registry.currency,
        },
        "membership_uuid_owner": payer_member.uuid,
        "allocations": allocations,
        "type_transaction": "NORMAL",
        "status": "ACTIVE",
        "date": date_str,
    });
    Ok(payload)
}

/// Minimal "now" formatter for Tricount's expected date format.
fn chrono_like_now() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    // Very rough: just compute YYYY-MM-DD 00:00:00.000000 via the OS via a date math approximation.
    // We don't depend on chrono; for best results the caller should pass created_at.
    let days = secs / 86_400;
    let (y, m, d) = days_to_ymd(days as i64 + 719_162); // 1970-01-01 is day 719162 in proleptic Gregorian
    format!("{:04}-{:02}-{:02} 00:00:00.000000", y, m, d)
}

/// Convert a proleptic Gregorian day number (0 = 0000-03-01) to (year, month, day).
fn days_to_ymd(mut n: i64) -> (i32, u32, u32) {
    // Simple algorithm based on Fliegel/Van Flandern.
    n += 2_400_001; // shift to JDN
    let a = n + 32_044;
    let b = (4 * a + 3) / 146_097;
    let c = a - (146_097 * b) / 4;
    let d = (4 * c + 3) / 1_461;
    let e = c - (1_461 * d) / 4;
    let m = (5 * e + 2) / 153;
    let day = (e - (153 * m + 2) / 5 + 1) as u32;
    let month = (m + 3 - 12 * (m / 10)) as u32;
    let year = (100 * b + d - 4_800 + m / 10) as i32;
    (year, month, day)
}

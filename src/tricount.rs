// Inspired by tricount-downloader by MrNachoX
// https://github.com/MrNachoX/tricount-downloader

use anyhow::{Context, Result};
use rsa::RsaPublicKey;
use rsa::pkcs1::EncodeRsaPublicKey;

const BASE_URL: &str = "https://api.tricount.bunq.com";

struct TricountClient {
    client: reqwest::Client,
    auth_token: String,
    user_id: i64,
}

impl TricountClient {
    async fn new() -> Result<Self> {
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
            .header("User-Agent", "com.bunq.tricount.android:RELEASE:7.0.7:3174:ANDROID:13:C")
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
        })
    }

    async fn fetch(&self, tricount_key: &str) -> Result<serde_json::Value> {
        let url = format!(
            "{}/v1/user/{}/registry?public_identifier_token={}",
            BASE_URL, self.user_id, tricount_key
        );

        let response = self
            .client
            .get(&url)
            .header("User-Agent", "com.bunq.tricount.android:RELEASE:7.0.7:3174:ANDROID:13:C")
            .header("X-Bunq-Client-Authentication", &self.auth_token)
            .header("app-id", &uuid::Uuid::new_v4().to_string())
            .header("X-Bunq-Client-Request-Id", &uuid::Uuid::new_v4().to_string())
            .send()
            .await
            .context("Failed to fetch Tricount data")?;

        if !response.status().is_success() {
            let status = response.status();
            anyhow::bail!("Tricount API error ({}). Check that the link/key is valid.", status);
        }

        let resp: serde_json::Value = response.json().await
            .context("Failed to parse response")?;

        Ok(resp)
    }
}

struct ParsedExpense {
    payer: String,
    amount: f64,
    currency: String,
    description: String,
    date: String,
    shares: Vec<(String, f64)>,
}

fn parse_tricount_data(data: &serde_json::Value) -> Result<(String, Vec<ParsedExpense>)> {
    let registry = &data["Response"][0]["Registry"];
    let title = registry["title"]
        .as_str()
        .unwrap_or("Untitled")
        .to_string();

    let entries = registry["all_registry_entry"]
        .as_array()
        .context("No entries found")?;

    let mut expenses = Vec::new();

    for entry in entries {
        let tx = &entry["RegistryEntry"];

        let tx_type = tx["type_transaction"].as_str().unwrap_or("");
        // Only import normal expenses
        if tx_type != "NORMAL" {
            continue;
        }

        let payer = tx["membership_owned"]["RegistryMembershipNonUser"]["alias"]["display_name"]
            .as_str()
            .unwrap_or("unknown")
            .to_string();

        let amount = tx["amount"]["value"]
            .as_str()
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
            .abs();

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
        // Parse "2025-06-01 12:00:00.000000" -> "2025-06-01"
        let date = if date_raw.len() >= 10 {
            date_raw[..10].to_string()
        } else {
            date_raw.to_string()
        };

        let allocations = tx["allocations"]
            .as_array()
            .context("No allocations")?;

        let mut shares = Vec::new();
        for alloc in allocations {
            let name = alloc["membership"]["RegistryMembershipNonUser"]["alias"]["display_name"]
                .as_str()
                .unwrap_or("unknown")
                .to_string();
            let share = alloc["amount"]["value"]
                .as_str()
                .and_then(|v| v.parse::<f64>().ok())
                .unwrap_or(0.0)
                .abs();
            shares.push((name, share));
        }

        if amount > 0.0 {
            expenses.push(ParsedExpense {
                payer,
                amount,
                currency,
                description,
                date,
                shares,
            });
        }
    }

    Ok((title, expenses))
}

/// Convert parsed Tricount expenses to LED import format lines.
fn to_led_lines(expenses: &[ParsedExpense]) -> Vec<String> {
    let mut lines = Vec::new();

    for exp in expenses {
        let mut parts = Vec::new();

        // Payer first
        parts.push(exp.payer.to_lowercase());

        // Other participants with fixed amounts
        for (name, share) in &exp.shares {
            if name.to_lowercase() == exp.payer.to_lowercase() {
                continue;
            }
            if *share == 0.0 {
                parts.push(format!("{}:0", name.to_lowercase()));
            } else {
                // Use fixed amount syntax
                parts.push(format!("{}:{}", name.to_lowercase(), share));
            }
        }

        // Amount, currency, label
        parts.push(format!("{}", exp.amount));
        parts.push(exp.currency.clone());

        let label = if exp.description.is_empty() {
            "expense".to_string()
        } else if exp.description.contains(' ') {
            format!("\"{}\"", exp.description)
        } else {
            exp.description.clone()
        };
        parts.push(label);

        // Date
        if !exp.date.is_empty() {
            parts.push(exp.date.clone());
        }

        lines.push(parts.join(" "));
    }

    lines
}

/// Import from a Tricount link. The key is extracted from the URL or passed directly.
pub async fn import_tricount(key: &str) -> Result<Vec<String>> {
    // Extract key from URL if full link is given
    let tricount_key = if key.contains('/') {
        key.rsplit('/').next().unwrap_or(key)
    } else {
        key
    };

    eprintln!("Authenticating with Tricount...");
    let client = TricountClient::new().await?;

    eprintln!("Fetching expenses...");
    let data = client.fetch(tricount_key).await?;

    let (title, mut expenses) = parse_tricount_data(&data)?;
    expenses.sort_by(|a, b| a.date.cmp(&b.date));
    eprintln!("Found {} expenses in \"{}\"", expenses.len(), title);

    let lines = to_led_lines(&expenses);
    Ok(lines)
}

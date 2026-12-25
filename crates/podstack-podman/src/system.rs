// SPDX-License-Identifier: GPL-3.0-or-later
//! `system.df` e amostras de `system.stats.subscribe` (host + containers).

use crate::util::{
    internal_error, json_int_any, json_str_any, param_bool, param_i64, value_to_string,
    HandlerResult,
};
use crate::Inner;
use serde_json::{json, Value};
use std::sync::Arc;

fn json_f64_any(value: &Value, keys: &[&str], default: f64) -> f64 {
    for key in keys {
        if let Some(v) = value.get(*key) {
            if let Some(n) = v.as_f64() {
                return n;
            }
            if let Some(text) = v.as_str() {
                if let Ok(n) = text.trim().parse::<f64>() {
                    return n;
                }
            }
        }
    }
    default
}

fn repo_split(tag: &str) -> (String, String) {
    match tag.rsplit_once(':') {
        Some((repo, tag)) if !repo.is_empty() && !tag.contains('/') => {
            (repo.to_string(), tag.to_string())
        }
        _ => (tag.to_string(), "latest".to_string()),
    }
}

fn image_is_dangling(image: &Value) -> bool {
    let tags = image.get("RepoTags").and_then(Value::as_array);
    match tags {
        None => true,
        Some(tags) if tags.is_empty() => true,
        Some(tags) => tags.iter().all(|tag| {
            let text = tag.as_str().unwrap_or("");
            text.is_empty() || text.starts_with("<none>")
        }),
    }
}

fn container_name(item: &Value) -> String {
    if let Some(names) = item.get("Names").and_then(Value::as_array) {
        if let Some(first) = names.first().and_then(value_to_string) {
            return first.trim_start_matches('/').to_string();
        }
    }
    json_str_any(item, &["Name", "name"], "")
}

/// `system.df {detailed?}`: payload bruto + seções normalizadas (api-rpc §4.1).
pub async fn df(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let detailed = param_bool(params, &["detailed"]).unwrap_or(true);
    let raw = inner.client.get_json("/system/df", &[]).await?;
    let raw = if raw.is_null() { json!({}) } else { raw };

    // images
    let images_raw = raw
        .get("Images")
        .or_else(|| raw.get("images"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut image_items = Vec::new();
    let mut images_size: i64 = 0;
    let mut images_reclaimable: i64 = 0;
    for image in &images_raw {
        let id = json_str_any(image, &["Id", "ID", "id"], "");
        if id.is_empty() {
            continue;
        }
        let size = json_int_any(image, &["Size", "size"], 0);
        let unique = json_int_any(image, &["UniqueSize", "uniqueSize"], size);
        let dangling = image_is_dangling(image);
        let containers = json_int_any(image, &["Containers", "containers"], 0);
        let unused = containers == 0;
        let repo_tags: Vec<String> = image
            .get("RepoTags")
            .and_then(Value::as_array)
            .map(|tags| tags.iter().filter_map(value_to_string).collect())
            .unwrap_or_default();
        let (repository, tag) = repo_tags
            .first()
            .filter(|t| !t.starts_with("<none>"))
            .map(|t| repo_split(t))
            .unwrap_or_else(|| (String::new(), String::new()));
        images_size += size.max(0);
        if dangling {
            images_reclaimable += unique.max(0);
        }
        image_items.push(json!({
            "id": id,
            "repository": repository,
            "tag": tag,
            "sizeBytes": size,
            "uniqueSizeBytes": unique,
            "containers": containers,
            "dangling": dangling,
            "unused": unused,
        }));
    }

    // containers
    let containers_raw = raw
        .get("Containers")
        .or_else(|| raw.get("containers"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut container_items = Vec::new();
    let mut containers_size: i64 = 0;
    let mut containers_reclaimable: i64 = 0;
    for container in &containers_raw {
        let id = json_str_any(container, &["Id", "ID", "id"], "");
        if id.is_empty() {
            continue;
        }
        let status = json_str_any(container, &["Status", "State", "state", "status"], "");
        let running = matches!(status.to_ascii_lowercase().as_str(), "running" | "paused");
        let size = json_int_any(
            container,
            &["SizeRw", "SizeRootFs", "Size", "size", "sizeBytes"],
            0,
        );
        containers_size += size.max(0);
        if !running {
            containers_reclaimable += size.max(0);
        }
        container_items.push(json!({
            "id": id,
            "name": container_name(container),
            "status": status,
            "sizeBytes": size,
            "running": running,
        }));
    }

    // volumes
    let volumes_raw = raw
        .get("Volumes")
        .or_else(|| raw.get("volumes"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut volume_items = Vec::new();
    let mut volumes_size: i64 = 0;
    let mut volumes_reclaimable: i64 = 0;
    for volume in &volumes_raw {
        let name = json_str_any(volume, &["VolumeName", "Name", "name"], "");
        if name.is_empty() {
            continue;
        }
        let size = json_int_any(volume, &["Size", "size"], 0);
        let reclaimable = json_int_any(
            volume,
            &["ReclaimableSize", "reclaimableSize", "reclaimable_size"],
            0,
        );
        let links = json_int_any(volume, &["Links", "links"], 0);
        let in_use = links > 0;
        volumes_size += size.max(0);
        if !in_use {
            volumes_reclaimable += reclaimable.max(0);
        }
        volume_items.push(json!({
            "name": name,
            "sizeBytes": size,
            "reclaimableBytes": reclaimable,
            "inUse": in_use,
        }));
    }

    // build cache (best-effort: Libpod pode variar o formato)
    let build_raw = raw
        .get("BuildCache")
        .or_else(|| raw.get("buildCache"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut build_size: i64 = 0;
    for entry in &build_raw {
        build_size += json_int_any(entry, &["Size", "size"], 0).max(0);
    }

    let total_reclaimable = images_reclaimable + containers_reclaimable + volumes_reclaimable;
    let section =
        |count: usize, size_bytes: i64, reclaimable_bytes: i64, items: Vec<Value>| -> Value {
            let mut map = serde_json::Map::new();
            map.insert("count".into(), json!(count));
            map.insert("sizeBytes".into(), json!(size_bytes));
            map.insert("reclaimableBytes".into(), json!(reclaimable_bytes));
            if detailed {
                map.insert("items".into(), json!(items));
            }
            Value::Object(map)
        };
    let sections = json!({
        "images": section(image_items.len(), images_size, images_reclaimable, image_items),
        "containers": section(container_items.len(), containers_size, containers_reclaimable, container_items),
        "volumes": section(volume_items.len(), volumes_size, volumes_reclaimable, volume_items),
        "buildCache": section(build_raw.len(), build_size, 0, Vec::new()),
    });
    Ok(json!({
        "json": raw,
        "detailed": detailed,
        "sections": sections,
        "totalReclaimableBytes": total_reclaimable,
    }))
}

fn read_text(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn host_cpu_percent() -> f64 {
    let Some(stat) = read_text("/proc/stat") else {
        return 0.0;
    };
    let line = stat.lines().next().unwrap_or("");
    let fields: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|v| v.parse::<u64>().ok())
        .collect();
    if fields.len() < 4 {
        return 0.0;
    }
    let total: u64 = fields.iter().sum();
    let idle = fields[3] + fields.get(4).copied().unwrap_or(0);
    if total == 0 {
        return 0.0;
    }
    (((total.saturating_sub(idle)) as f64) / total as f64 * 100.0 * 100.0).round() / 100.0
}

fn host_memory() -> (u64, u64) {
    let Some(meminfo) = read_text("/proc/meminfo") else {
        return (0, 0);
    };
    let mut total = 0u64;
    let mut available = 0u64;
    for line in meminfo.lines() {
        let mut parts = line.split_whitespace();
        let Some(key) = parts.next() else { continue };
        let value = parts
            .next()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        match key {
            "MemTotal:" => total = value.saturating_mul(1024),
            "MemAvailable:" => available = value.saturating_mul(1024),
            _ => {}
        }
    }
    (total.saturating_sub(available), total)
}

fn host_net() -> (u64, u64) {
    let Some(data) = read_text("/proc/net/dev") else {
        return (0, 0);
    };
    let mut rx = 0u64;
    let mut tx = 0u64;
    for line in data.lines().skip(2) {
        let Some((_, rest)) = line.split_once(':') else {
            continue;
        };
        let fields: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|v| v.parse::<u64>().ok())
            .collect();
        if fields.len() >= 9 {
            rx = rx.saturating_add(fields[0]);
            tx = tx.saturating_add(fields[8]);
        }
    }
    (rx, tx)
}

fn host_disk() -> (u64, u64) {
    let Some(data) = read_text("/proc/diskstats") else {
        return (0, 0);
    };
    let mut read = 0u64;
    let mut write = 0u64;
    for line in data.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 {
            continue;
        }
        // Ignora partições/loops? soma tudo é suficiente para uma visão geral.
        let sectors_read = fields[5].parse::<u64>().unwrap_or(0);
        let sectors_written = fields[9].parse::<u64>().unwrap_or(0);
        read = read.saturating_add(sectors_read.saturating_mul(512));
        write = write.saturating_add(sectors_written.saturating_mul(512));
    }
    (read, write)
}

fn now_millis() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn host_sample() -> Value {
    let (mem_used, mem_total) = host_memory();
    let (net_rx, net_tx) = host_net();
    let (disk_read, disk_write) = host_disk();
    let mem_percent = if mem_total > 0 {
        ((mem_used as f64 / mem_total as f64) * 100.0 * 100.0).round() / 100.0
    } else {
        0.0
    };
    json!({
        "ts": now_millis(),
        "cpuPercent": host_cpu_percent(),
        "memUsed": mem_used,
        "memTotal": mem_total,
        "memPercent": mem_percent,
        "netRx": net_rx,
        "netTx": net_tx,
        "diskRead": disk_read,
        "diskWrite": disk_write,
    })
}

async fn running_containers(inner: &Arc<Inner>) -> Vec<Value> {
    let Ok(list) = inner
        .client
        .get_json("/containers/json", &[("all", "false")])
        .await
    else {
        return Vec::new();
    };
    let raw = list.as_array().cloned().unwrap_or_default();
    let mut out = Vec::new();
    for item in raw.into_iter().take(50) {
        let id = json_str_any(&item, &["Id", "ID", "id"], "");
        if id.is_empty() {
            continue;
        }
        let name = container_name(&item);
        let stats = inner
            .client
            .get_json(
                "/containers/stats",
                &[("stream", "false"), ("containers", id.as_str())],
            )
            .await
            .unwrap_or(Value::Null);
        let stats = if let Some(list) = stats.as_array() {
            list.first().cloned().unwrap_or(Value::Null)
        } else {
            stats
        };
        out.push(json!({
            "id": id,
            "name": name,
            "cpuPercent": json_f64_any(&stats, &["CPU", "cpuPercent", "cpu_percent"], 0.0),
            "memUsed": json_int_any(&stats, &["MemUsage", "memUsage", "memUsed"], 0),
            "memLimit": json_int_any(&stats, &["MemLimit", "memLimit"], 0),
            "memPercent": json_f64_any(&stats, &["MemPerc", "memPercent", "mem_percent"], 0.0),
            "netRx": json_int_any(&stats, &["NetInput", "netInput", "netRx"], 0),
            "netTx": json_int_any(&stats, &["NetOutput", "netOutput", "netTx"], 0),
            "diskRead": json_int_any(&stats, &["BlockInput", "blockInput", "diskRead"], 0),
            "diskWrite": json_int_any(&stats, &["BlockOutput", "blockOutput", "diskWrite"], 0),
            "pids": json_int_any(&stats, &["PIDs", "pids"], 0),
        }));
    }
    out
}

/// `system.stats.subscribe`: coleta única e limitada (sem thread/assinatura).
pub async fn stats_subscribe(inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let interval = param_i64(params, &["intervalSeconds", "interval_seconds", "interval"])
        .unwrap_or(2)
        .clamp(1, 10);
    let mut host = host_sample();
    let mut containers = running_containers(inner).await;
    // Sem threads/stream contínuo: uma amostra por chamada.
    let ts = now_millis();
    host["ts"] = json!(ts);
    for container in containers.iter_mut() {
        if let Some(obj) = container.as_object_mut() {
            obj.insert("ts".into(), json!(ts));
        }
    }
    let sample = json!({
        "ts": ts,
        "host": host,
        "containers": containers,
    });
    let subscription_id = inner.next_subscription_id("sysstats");
    Ok(json!({
        "subscriptionId": subscription_id,
        "intervalSeconds": interval,
        "ts": ts,
        "host": host,
        "containers": containers,
        "samples": [sample],
        "samplesCount": 1,
        "truncated": false,
        "dropped": 0,
    }))
}

/// `system.stats.unsubscribe`: compatibilidade sem estado de assinatura.
pub async fn stats_unsubscribe(_inner: &Arc<Inner>, params: &Value) -> HandlerResult<Value> {
    let subscription_id = json_str_any(params, &["subscriptionId", "subscription_id"], "");
    if subscription_id.is_empty() {
        return Err(internal_error(
            "Informe a subscription de stats.",
            Some("subscriptionId".to_string()),
        ));
    }
    Ok(json!({"subscriptionId": subscription_id, "cancelled": false}))
}

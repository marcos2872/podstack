// SPDX-License-Identifier: GPL-3.0-or-later
//! Filtros e ordenação puros para as listas (§2.4).

use crate::backend::view_models::{
    ContainerVm, ImageVm, MachineState, MachineVm, NetworkVm, VolumeVm,
};
use crate::format::matches_query;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContainerFilter {
    All,
    Running,
    Stopped,
}

impl ContainerFilter {
    pub fn matches(self, c: &ContainerVm) -> bool {
        match self {
            ContainerFilter::All => true,
            ContainerFilter::Running => c.state.is_active(),
            ContainerFilter::Stopped => !c.state.is_active(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsageFilter {
    All,
    InUse,
    Unused,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NetworkFilter {
    All,
    InUse,
    Default,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineFilter {
    All,
    Running,
    Stopped,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ContainerSort {
    #[default]
    Name,
    Created,
    Status,
    Image,
}

impl ContainerSort {
    pub fn label_key(self) -> &'static str {
        match self {
            ContainerSort::Name => "Nome",
            ContainerSort::Created => "Criado",
            ContainerSort::Status => "Status",
            ContainerSort::Image => "Imagem",
        }
    }

    pub fn all() -> [ContainerSort; 4] {
        [
            ContainerSort::Name,
            ContainerSort::Created,
            ContainerSort::Status,
            ContainerSort::Image,
        ]
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ImageSort {
    #[default]
    Name,
    Size,
    Usage,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MachineSort {
    #[default]
    Name,
    State,
    Created,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortOrder {
    Asc,
    Desc,
}

impl SortOrder {
    pub fn toggle(self) -> Self {
        match self {
            SortOrder::Asc => SortOrder::Desc,
            SortOrder::Desc => SortOrder::Asc,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortSpec<T> {
    pub key: T,
    pub order: SortOrder,
}

impl<T: Default> Default for SortSpec<T> {
    fn default() -> Self {
        Self {
            key: T::default(),
            order: SortOrder::Asc,
        }
    }
}

fn order_str(a: &str, b: &str, order: SortOrder) -> std::cmp::Ordering {
    let ord = a.to_lowercase().cmp(&b.to_lowercase());
    match order {
        SortOrder::Asc => ord,
        SortOrder::Desc => ord.reverse(),
    }
}

fn order_num(a: i64, b: i64, order: SortOrder) -> std::cmp::Ordering {
    let ord = a.cmp(&b);
    match order {
        SortOrder::Asc => ord,
        SortOrder::Desc => ord.reverse(),
    }
}

/// Containers filtrados por busca (nome, imagem, ID curto, portas, redes/projeto),
/// status e projeto Compose; ordenação estável.
pub fn filter_containers<'a>(
    items: &'a [ContainerVm],
    query: &str,
    filter: ContainerFilter,
    project: Option<&str>,
    sort: ContainerSort,
    order: SortOrder,
) -> Vec<&'a ContainerVm> {
    let mut out: Vec<&ContainerVm> = items
        .iter()
        .filter(|c| filter.matches(c))
        .filter(|c| match project {
            Some(project) if !project.is_empty() => c.project.as_deref() == Some(project),
            _ => true,
        })
        .filter(|c| {
            let ports = c.ports_summary();
            let nets = c.networks.join(" ");
            let labels: String = c
                .labels
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(" ");
            matches_query(
                &[
                    &c.name,
                    &c.image,
                    &c.id,
                    &ports,
                    &nets,
                    &labels,
                    c.project.as_deref().unwrap_or(""),
                ],
                query,
            )
        })
        .collect();
    out.sort_by(|a, b| match sort {
        ContainerSort::Name => order_str(&a.name, &b.name, order),
        ContainerSort::Image => {
            order_str(&a.image, &b.image, order).then_with(|| order_str(&a.name, &b.name, order))
        }
        ContainerSort::Status => {
            let sa = a.state as u8;
            let sb = b.state as u8;
            order_num(sa as i64, sb as i64, order)
                .then_with(|| order_str(&a.name, &b.name, SortOrder::Asc))
        }
        ContainerSort::Created => {
            let ta = a.created_at.map(|t| t.timestamp()).unwrap_or(0);
            let tb = b.created_at.map(|t| t.timestamp()).unwrap_or(0);
            order_num(ta, tb, order).then_with(|| order_str(&a.name, &b.name, SortOrder::Asc))
        }
    });
    out
}

pub fn filter_images<'a>(
    items: &'a [ImageVm],
    query: &str,
    filter: UsageFilter,
    sort: ImageSort,
    order: SortOrder,
) -> Vec<&'a ImageVm> {
    let mut out: Vec<&ImageVm> = items
        .iter()
        .filter(|img| match filter {
            UsageFilter::All => true,
            UsageFilter::InUse => img.in_use(),
            UsageFilter::Unused => !img.in_use(),
        })
        .filter(|img| {
            matches_query(
                &[
                    &img.repo_tag(),
                    &img.repository,
                    &img.tag,
                    &img.id,
                    &img.tags.join(" "),
                ],
                query,
            )
        })
        .collect();
    out.sort_by(|a, b| match sort {
        ImageSort::Name => order_str(&a.repo_tag(), &b.repo_tag(), order),
        ImageSort::Size => order_num(a.size_bytes as i64, b.size_bytes as i64, order)
            .then_with(|| order_str(&a.repo_tag(), &b.repo_tag(), SortOrder::Asc)),
        ImageSort::Usage => order_num(a.containers as i64, b.containers as i64, order)
            .then_with(|| order_str(&a.repo_tag(), &b.repo_tag(), SortOrder::Asc)),
    });
    out
}

pub fn filter_volumes<'a>(
    items: &'a [VolumeVm],
    query: &str,
    filter: UsageFilter,
) -> Vec<&'a VolumeVm> {
    let mut out: Vec<&VolumeVm> = items
        .iter()
        .filter(|v| match filter {
            UsageFilter::All => true,
            UsageFilter::InUse => v.in_use(),
            UsageFilter::Unused => v.is_unused(),
        })
        .filter(|v| {
            matches_query(
                &[
                    &v.name,
                    &v.driver,
                    &v.containers.join(" "),
                    v.mountpoint.as_deref().unwrap_or(""),
                ],
                query,
            )
        })
        .collect();
    out.sort_by(|a, b| order_str(&a.name, &b.name, SortOrder::Asc));
    out
}

pub fn filter_networks<'a>(
    items: &'a [NetworkVm],
    query: &str,
    filter: NetworkFilter,
) -> Vec<&'a NetworkVm> {
    let mut out: Vec<&NetworkVm> = items
        .iter()
        .filter(|n| match filter {
            NetworkFilter::All => true,
            NetworkFilter::InUse => n.in_use(),
            NetworkFilter::Default => n.is_default,
        })
        .filter(|n| {
            matches_query(
                &[
                    &n.name,
                    &n.driver,
                    n.subnet.as_deref().unwrap_or(""),
                    &n.containers.join(" "),
                ],
                query,
            )
        })
        .collect();
    out.sort_by(|a, b| order_str(&a.name, &b.name, SortOrder::Asc));
    out
}

pub fn filter_machines<'a>(
    items: &'a [MachineVm],
    query: &str,
    filter: MachineFilter,
    sort: MachineSort,
    order: SortOrder,
) -> Vec<&'a MachineVm> {
    let mut out: Vec<&MachineVm> = items
        .iter()
        .filter(|m| match filter {
            MachineFilter::All => true,
            MachineFilter::Running => m.state.is_running(),
            MachineFilter::Stopped => !m.state.is_running(),
        })
        .filter(|m| {
            matches_query(
                &[
                    &m.name,
                    &m.distro,
                    &m.distro_version,
                    &m.ssh_target(),
                    &m.resources_summary(),
                ],
                query,
            )
        })
        .collect();
    out.sort_by(|a, b| match sort {
        MachineSort::Name => order_str(&a.name, &b.name, order),
        MachineSort::State => {
            let sa = matches!(a.state, MachineState::Running) as i64;
            let sb = matches!(b.state, MachineState::Running) as i64;
            order_num(sa, sb, order).then_with(|| order_str(&a.name, &b.name, SortOrder::Asc))
        }
        MachineSort::Created => {
            let ta = a.created_at.map(|t| t.timestamp()).unwrap_or(0);
            let tb = b.created_at.map(|t| t.timestamp()).unwrap_or(0);
            order_num(ta, tb, order).then_with(|| order_str(&a.name, &b.name, SortOrder::Asc))
        }
    });
    out
}

/// Projetos Compose distintos presentes na lista, ordenados.
pub fn compose_projects(items: &[ContainerVm]) -> Vec<String> {
    let mut projects: Vec<String> = items
        .iter()
        .filter_map(|c| c.project.clone())
        .filter(|p| !p.is_empty())
        .collect();
    projects.sort();
    projects.dedup();
    projects
}

/// Conta itens por filtro de status para os segmentos.
pub fn container_status_counts(items: &[ContainerVm]) -> (usize, usize, usize) {
    let running = items.iter().filter(|c| c.state.is_active()).count();
    let stopped = items.len().saturating_sub(running);
    (items.len(), running, stopped)
}

/// Auditoria: filtra por resultado, cliente e busca.
pub fn filter_audit<'a>(
    events: &'a [crate::backend::view_models::AuditEventVm],
    query: &str,
    result_filter: AuditFilter,
    client: Option<&str>,
) -> Vec<&'a crate::backend::view_models::AuditEventVm> {
    events
        .iter()
        .filter(|e| match result_filter {
            AuditFilter::All => true,
            AuditFilter::Allowed => e.result.is_allowed(),
            AuditFilter::Denied => e.result.is_denied(),
            AuditFilter::Errors => e.result.is_error(),
        })
        .filter(|e| match client {
            Some(c) if !c.is_empty() => e.client == c,
            _ => true,
        })
        .filter(|e| {
            matches_query(
                &[
                    &e.action_label,
                    &e.capability,
                    &e.resource,
                    &e.client,
                    &e.session,
                    &e.args_redacted,
                ],
                query,
            )
        })
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AuditFilter {
    #[default]
    All,
    Allowed,
    Denied,
    Errors,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::view_models::parse_containers;
    use serde_json::json;

    fn containers() -> Vec<ContainerVm> {
        parse_containers(&json!({
            "containers": [
                {"id": "1", "name": "api", "image": "nginx:1.27", "state": "running", "Labels": {"com.docker.compose.project": "shop"}, "Ports": [{"hostPort": 8080, "containerPort": 80}]},
                {"id": "2", "name": "db", "image": "postgres", "state": "running", "Labels": {"com.docker.compose.project": "shop"}},
                {"id": "3", "name": "worker", "image": "node:22", "state": "exited"},
                {"id": "4", "name": "migrate", "image": "alpine", "state": "exited", "status": "Exited (137)"}
            ]
        }))
    }

    #[test]
    fn filters_containers_by_status_project_and_query() {
        let items = containers();
        let all = filter_containers(
            &items,
            "",
            ContainerFilter::All,
            None,
            ContainerSort::Name,
            SortOrder::Asc,
        );
        assert_eq!(all.len(), 4);
        assert_eq!(all[0].name, "api");
        let running = filter_containers(
            &items,
            "",
            ContainerFilter::Running,
            None,
            ContainerSort::Name,
            SortOrder::Asc,
        );
        assert_eq!(running.len(), 2);
        let stopped = filter_containers(
            &items,
            "",
            ContainerFilter::Stopped,
            None,
            ContainerSort::Name,
            SortOrder::Asc,
        );
        assert_eq!(stopped.len(), 2);
        let shop = filter_containers(
            &items,
            "",
            ContainerFilter::All,
            Some("shop"),
            ContainerSort::Name,
            SortOrder::Asc,
        );
        assert_eq!(
            shop.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(),
            vec!["api", "db"]
        );
        let by_port = filter_containers(
            &items,
            "8080",
            ContainerFilter::All,
            None,
            ContainerSort::Name,
            SortOrder::Asc,
        );
        assert_eq!(by_port.len(), 1);
        assert_eq!(by_port[0].name, "api");
        let by_project = filter_containers(
            &items,
            "shop",
            ContainerFilter::All,
            None,
            ContainerSort::Name,
            SortOrder::Asc,
        );
        assert_eq!(by_project.len(), 2);
        assert_eq!(compose_projects(&items), vec!["shop".to_string()]);
        assert_eq!(container_status_counts(&items), (4, 2, 2));
    }

    #[test]
    fn sorts_containers_asc_desc() {
        let items = containers();
        let desc = filter_containers(
            &items,
            "",
            ContainerFilter::All,
            None,
            ContainerSort::Name,
            SortOrder::Desc,
        );
        let names: Vec<&str> = desc.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["worker", "migrate", "db", "api"]);
    }

    #[test]
    fn images_volumes_networks_and_machines_filters() {
        let images = crate::backend::view_models::parse_images(&json!({
            "images": [
                {"id": "1", "repository": "nginx", "tag": "1.27", "sizeBytes": 100, "containers": 2},
                {"id": "2", "repository": "alpine", "tag": "3.20", "sizeBytes": 50, "containers": 0}
            ]
        }));
        assert_eq!(
            filter_images(
                &images,
                "",
                UsageFilter::InUse,
                ImageSort::Size,
                SortOrder::Asc
            )
            .len(),
            1
        );
        assert_eq!(
            filter_images(
                &images,
                "",
                UsageFilter::Unused,
                ImageSort::Size,
                SortOrder::Asc
            )
            .len(),
            1
        );
        let sorted = filter_images(
            &images,
            "",
            UsageFilter::All,
            ImageSort::Size,
            SortOrder::Desc,
        );
        assert_eq!(sorted[0].repo_tag(), "nginx:1.27");
        assert_eq!(
            filter_images(
                &images,
                "alpine",
                UsageFilter::All,
                ImageSort::Name,
                SortOrder::Asc
            )
            .len(),
            1
        );

        let volumes = crate::backend::view_models::parse_volumes(&json!({
            "items": [
                {"name": "used", "links": 1, "usageKnown": true},
                {"name": "unused", "links": 0, "usageKnown": true},
                {"name": "unknown", "links": null, "usageKnown": false},
                {"name": "legacy", "links": 0}
            ],
            "total": 4
        }));
        let unused: Vec<&str> = filter_volumes(&volumes, "", UsageFilter::Unused)
            .into_iter()
            .map(|v| v.name.as_str())
            .collect();
        assert_eq!(unused, vec!["legacy", "unused"]);
        let all = filter_volumes(&volumes, "", UsageFilter::All);
        assert_eq!(all.len(), 4);
        let in_use: Vec<&str> = filter_volumes(&volumes, "", UsageFilter::InUse)
            .into_iter()
            .map(|v| v.name.as_str())
            .collect();
        assert_eq!(in_use, vec!["used"]);
        assert!(
            filter_volumes(&volumes, "", UsageFilter::Unused)
                .iter()
                .all(|v| v.name != "unknown"),
            "volume com uso desconhecido não pode entrar no filtro Sem uso"
        );

        let machines = crate::backend::view_models::parse_machines(&json!({
            "machines": [
                {"name": "web-01", "distro": "ubuntu:24.04", "state": "running"},
                {"name": "build", "distro": "fedora:42", "state": "stopped"}
            ]
        }));
        assert_eq!(
            filter_machines(
                &machines,
                "",
                MachineFilter::Running,
                MachineSort::Name,
                SortOrder::Asc
            )
            .len(),
            1
        );
        assert_eq!(
            filter_machines(
                &machines,
                "fedora",
                MachineFilter::All,
                MachineSort::Name,
                SortOrder::Asc
            )
            .len(),
            1
        );
    }
}

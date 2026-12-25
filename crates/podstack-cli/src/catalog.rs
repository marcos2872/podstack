// SPDX-License-Identifier: GPL-3.0-or-later
//! Catálogo local machine-readable (`capabilities`/`schema`) e utilitários.

use podstack_protocol::{API_VERSION, ENVELOPE_API};
use serde_json::{json, Map, Value};

fn flag(spec: &str) -> Value {
    let parts: Vec<&str> = spec.split('|').collect();
    let name = parts.first().copied().unwrap_or("");
    let short = parts.get(1).copied().unwrap_or("");
    let kind = parts.get(2).copied().unwrap_or("bool");
    let description = parts.get(3).copied().unwrap_or("");
    json!({
        "name": name,
        "short": if short.is_empty() || short == "-" { Value::Null } else { json!(short) },
        "takesValue": kind == "value",
        "description": description,
    })
}

fn arg(spec: &str) -> Value {
    let optional = spec.ends_with('?');
    let variadic = spec.ends_with('*');
    let name = spec.trim_end_matches(['?', '*']);
    json!({
        "name": name,
        "required": !optional,
        "variadic": variadic,
    })
}

fn canonical_argv(command: &str, args: &[&str], json_mode: bool) -> Value {
    let mut argv: Vec<String> = vec!["podstack".into()];
    argv.extend(command.split_whitespace().map(ToString::to_string));
    for spec in args {
        let optional = spec.ends_with('?');
        let variadic = spec.ends_with('*');
        let name = spec.trim_end_matches(['?', '*']);
        let token = if variadic {
            format!("<{name}...>")
        } else if optional {
            format!("[<{name}>]")
        } else {
            format!("<{name}>")
        };
        argv.push(token);
    }
    if json_mode {
        argv.push("--json".into());
    }
    json!(argv)
}

#[allow(clippy::too_many_arguments)]
fn entry(
    id: &str,
    command: &str,
    aliases: &[&str],
    summary: &str,
    risk: &str,
    rpc: &[&str],
    args: &[&str],
    flags: &[&str],
    streaming: bool,
    interactive: bool,
) -> Value {
    let positional: Vec<Value> = args.iter().map(|s| arg(s)).collect();
    let argv = canonical_argv(command, args, true);
    json!({
        "id": id,
        "command": command,
        "aliases": aliases,
        "summary": summary,
        "risk": risk,
        "riskClass": risk,
        "rpc": rpc,
        "method": rpc.first().copied(),
        "streaming": streaming,
        "interactive": interactive,
        "positional": positional,
        "args": positional,
        "flags": flags.iter().map(|s| flag(s)).collect::<Vec<_>>(),
        "canonicalArgv": argv,
        "argv": argv,
        "exampleArgv": canonical_argv(command, args, true),
    })
}

fn commands() -> Vec<Value> {
    let mut out = Vec::new();
    let mut add = |value: Value| out.push(value);

    // Descoberta / sistema
    add(entry(
        "capabilities",
        "capabilities",
        &["system capabilities"],
        "Catálogo local de comandos, risco, RPC e argv canônico",
        "R",
        &[],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "schema",
        "schema",
        &["schema --command"],
        "Schema JSON do catálogo; filtra um comando com --command",
        "R",
        &[],
        &[],
        &["--command|-|value|Filtra o schema por id, comando, alias ou método RPC"],
        false,
        false,
    ));
    add(entry(
        "system.status",
        "system status",
        &["status"],
        "Estado do daemon e do engine",
        "R",
        &["system.status"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "system.capabilities",
        "system capabilities",
        &[],
        "Métodos declarados pelo daemon conectado",
        "R",
        &["system.capabilities"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "system.df",
        "system df",
        &[],
        "Uso de disco e espaço recuperável",
        "R",
        &["system.df"],
        &[],
        &["--detailed|-|bool|Inclui detalhes por recurso"],
        false,
        false,
    ));
    add(entry(
        "system.doctor",
        "system doctor",
        &["doctor"],
        "Diagnóstico do daemon, engine e socket",
        "R",
        &["system.doctor"],
        &[],
        &["--deep|-|bool|Executa verificações profundas"],
        false,
        false,
    ));
    add(entry(
        "system.report",
        "system report",
        &["report"],
        "Gera relatório redigido de diagnóstico",
        "R",
        &["system.report"],
        &[],
        &["--include-logs|-|bool|Inclui logs redigidos"],
        false,
        false,
    ));
    add(entry(
        "system.prune",
        "system prune",
        &[],
        "Remove imagens/volumes e cache de build conforme flags",
        "D",
        &["images.prune", "volumes.prune", "builds.prune"],
        &[],
        &[
            "--images|-|bool|Remove imagens não usadas",
            "--volumes|-|bool|Remove volumes não usados",
            "--build-cache|-|bool|Remove cache de build",
        ],
        false,
        false,
    ));
    add(entry(
        "system.logs",
        "system logs",
        &[],
        "Logs do daemon/engine (limitado; use --for com --follow)",
        "R",
        &["system.logs"],
        &[],
        &[
            "--follow|-|bool|Acompanha logs (limitado por --for)",
            "--since|-|value|Início (ex.: 7d ou RFC3339)",
            "--level|-|value|Nível mínimo",
            "--component|-|value|Componente",
            "--tail|-|value|Número de linhas",
        ],
        true,
        false,
    ));
    add(entry(
        "system.stats",
        "system stats",
        &["top"],
        "Estatísticas do host/containers (amostra limitada)",
        "R",
        &["system.stats.subscribe"],
        &[],
        &[
            "--once|-|bool|Coleta uma amostra",
            "--interval|-|value|Intervalo (ex.: 2s)",
        ],
        true,
        false,
    ));
    add(entry(
        "system.disk",
        "system disk",
        &[],
        "Uso de disco do host",
        "R",
        &["system.disk"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "system.emulation",
        "system emulation",
        &[],
        "Suporte a emulação/binfmt",
        "R",
        &["system.emulation"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "system.engine.start",
        "system engine start",
        &[],
        "Inicia o engine rootless",
        "P",
        &["system.engineStart"],
        &[],
        &[],
        false,
        false,
    ));

    // Containers
    add(entry(
        "container.ls",
        "container ls",
        &[
            "container list",
            "container ps",
            "containers ls",
            "ps",
            "containers list",
        ],
        "Lista containers",
        "R",
        &["containers.list"],
        &[],
        &[
            "--all|-a|bool|Inclui containers parados",
            "--state|-|value|Filtra por running/stopped/paused",
            "--running|-r|bool|Somente em execução",
            "--stopped|-s|bool|Somente parados",
        ],
        false,
        false,
    ));
    add(entry(
        "container.get",
        "container get",
        &["containers get"],
        "Obtém metadados de um container",
        "R",
        &["containers.get"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "container.inspect",
        "container inspect",
        &["inspect", "containers inspect"],
        "Inspeciona o JSON bruto de um container (redigido)",
        "R",
        &["containers.inspect"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "container.create",
        "container create",
        &["containers create"],
        "Cria um container",
        "M",
        &["containers.create"],
        &["command*"],
        &[
            "--image|-|value|Imagem (ou primeiro posicional)",
            "--name|-|value|Nome",
            "--port|-|value|Mapeamento host:container[/proto] (repetível)",
            "--env|-|value|Variável K=V (repetível)",
            "--env-file|-|value|Arquivo de variáveis",
            "--mount|-|value|Montagem src:dst[:ro] (repetível)",
            "--label|-|value|Label K=V (repetível)",
            "--restart|-|value|Política no/always/unless-stopped/on-failure",
            "--cpus|-|value|CPUs",
            "--memory|-|value|Memória (ex.: 512m)",
            "--network|-|value|Rede",
            "--workdir|-|value|Diretório de trabalho",
            "--user|-|value|Usuário",
            "--rm|-|bool|Remove ao sair",
            "--init|-|bool|Usa init",
            "--privileged|-|bool|Modo privilegiado",
            "--read-only|-|bool|Rootfs somente leitura",
            "--expose-lan|-|bool|Expõe portas na LAN",
            "--start|-|bool|Inicia após criar",
            "--no-start|-|bool|Cria sem iniciar",
        ],
        false,
        false,
    ));
    for (verb, id, rpc, summary, risk, flags) in [
        (
            "start",
            "container.start",
            "containers.start",
            "Inicia containers",
            "M",
            "",
        ),
        (
            "stop",
            "container.stop",
            "containers.stop",
            "Para containers",
            "M",
            "",
        ),
        (
            "restart",
            "container.restart",
            "containers.restart",
            "Reinicia containers",
            "M",
            "",
        ),
        (
            "pause",
            "container.pause",
            "containers.pause",
            "Pausa containers",
            "M",
            "",
        ),
        (
            "unpause",
            "container.unpause",
            "containers.unpause",
            "Retoma containers pausados",
            "M",
            "",
        ),
    ] {
        let cmd = format!("container {verb}");
        let alias = format!("containers {verb}");
        add(entry(
            id,
            &cmd,
            &[alias.as_str()],
            summary,
            risk,
            &[rpc],
            &["ids*"],
            if flags.is_empty() {
                &[]
            } else {
                &["--signal|-s|value|Sinal"]
            },
            false,
            false,
        ));
    }
    add(entry(
        "container.kill",
        "container kill",
        &["kill", "containers kill"],
        "Envia sinal a containers",
        "M",
        &["containers.kill"],
        &["ids*"],
        &["--signal|-s|value|Sinal (default SIGKILL)"],
        false,
        false,
    ));
    add(entry(
        "container.rm",
        "container rm",
        &[
            "container remove",
            "rm",
            "containers rm",
            "containers remove",
        ],
        "Remove containers",
        "D",
        &["containers.remove"],
        &["ids*"],
        &[
            "--force|-f|bool|Remove mesmo em execução",
            "--volumes|-v|bool|Remove volumes anônimos",
        ],
        false,
        false,
    ));
    add(entry(
        "container.rename",
        "container rename",
        &["containers rename"],
        "Renomeia um container",
        "M",
        &["containers.rename"],
        &["id", "name"],
        &[],
        false,
        false,
    ));
    add(entry(
        "container.duplicate",
        "container duplicate",
        &["containers duplicate"],
        "Duplica um container",
        "M",
        &["containers.duplicate"],
        &["id"],
        &["--name|-|value|Nome da cópia"],
        false,
        false,
    ));
    add(entry(
        "container.logs",
        "container logs",
        &["containers logs"],
        "Logs de um container (follow limitado por --for)",
        "R",
        &["containers.logs.subscribe"],
        &["id"],
        &[
            "--tail|-|value|Últimas N linhas",
            "--follow|-f|bool|Acompanha (limite padrão 10s)",
            "--since|-|value|Início",
            "--timestamps|-|bool|Inclui timestamps",
        ],
        true,
        false,
    ));
    add(entry(
        "container.stats",
        "container stats",
        &["containers stats"],
        "Estatísticas de consumo de um container",
        "R",
        &["containers.stats.subscribe"],
        &["id"],
        &["--once|-|bool|Uma amostra", "--interval|-|value|Intervalo"],
        true,
        false,
    ));
    add(entry(
        "container.exec",
        "container exec",
        &["exec", "containers exec"],
        "Executa comando one-shot (não-TTY); use --separador antes do comando",
        "M",
        &["containers.exec"],
        &["id", "command*"],
        &[
            "--stdin|-|bool|Envia stdin da entrada padrão",
            "--user|-|value|Usuário",
            "--workdir|-|value|Diretório de trabalho",
        ],
        false,
        false,
    ));
    add(entry(
        "container.files.ls",
        "container files ls",
        &["containers files ls"],
        "Lista arquivos dentro do container",
        "R",
        &["containers.files.list"],
        &["id"],
        &["--path|-|value|Caminho remoto"],
        false,
        false,
    ));
    add(entry(
        "container.files.download",
        "container files download",
        &["containers files download"],
        "Baixa arquivo do container para o host",
        "M",
        &["containers.files.download"],
        &["id", "path"],
        &[
            "--output|-o|value|Destino local",
            "--destination|-|value|Destino local",
        ],
        false,
        false,
    ));
    add(entry(
        "container.files.upload",
        "container files upload",
        &["containers files upload"],
        "Envia arquivo do host para o container",
        "M",
        &["containers.files.upload"],
        &["id", "source", "path"],
        &[
            "--source|-|value|Origem local",
            "--path|-|value|Destino remoto",
        ],
        false,
        false,
    ));
    add(entry(
        "container.top",
        "container top",
        &[],
        "Processos em execução no container",
        "R",
        &["containers.top"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "container.changes",
        "container changes",
        &[],
        "Alterações no filesystem do container",
        "R",
        &["containers.changes"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "container.export",
        "container export",
        &[],
        "Exporta filesystem do container para tar",
        "M",
        &["containers.export"],
        &["id", "path"],
        &[],
        false,
        false,
    ));
    add(entry(
        "container.commit",
        "container commit",
        &[],
        "Cria imagem a partir do container",
        "M",
        &["containers.commit"],
        &["id"],
        &[
            "--repo|-|value|Repositório da imagem",
            "--tag|-|value|Tag",
            "--message|-|value|Mensagem de commit",
        ],
        false,
        false,
    ));
    add(entry(
        "container.expose-lan",
        "container expose-lan",
        &[],
        "Liga/desliga exposição LAN das portas do container",
        "P",
        &["containers.exposeLan"],
        &["id"],
        &["--on|-|bool|Liga", "--off|-|bool|Desliga"],
        false,
        false,
    ));
    add(entry(
        "container.checkpoint",
        "container checkpoint",
        &["checkpoint"],
        "Checkpoint CRIU (legado)",
        "M",
        &["containers.checkpoint"],
        &["id"],
        &[
            "--leave-running|-|bool|Mantém rodando",
            "--tcp-established|-|bool|Inclui TCP",
        ],
        false,
        false,
    ));
    add(entry(
        "container.restore",
        "container restore",
        &["restore"],
        "Restore CRIU (legado)",
        "M",
        &["containers.restore"],
        &["id"],
        &["--tcp-established|-|bool|Inclui TCP"],
        false,
        false,
    ));

    // Imagens
    add(entry(
        "image.ls",
        "image ls",
        &["image list", "images", "images ls", "images list"],
        "Lista imagens",
        "R",
        &["images.list"],
        &[],
        &["--all|-a|bool|Inclui imagens intermediárias"],
        false,
        false,
    ));
    add(entry(
        "image.get",
        "image get",
        &["images get"],
        "Metadados de uma imagem",
        "R",
        &["images.get"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "image.inspect",
        "image inspect",
        &["images inspect"],
        "Inspeciona uma imagem",
        "R",
        &["images.inspect"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "image.history",
        "image history",
        &["images history"],
        "Histórico de camadas da imagem",
        "R",
        &["images.history"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "image.pull",
        "image pull",
        &["images pull"],
        "Baixa uma imagem",
        "M",
        &["images.pull"],
        &["reference"],
        &["--platform|-|value|Plataforma (ex.: linux/amd64)"],
        true,
        false,
    ));
    add(entry(
        "image.push",
        "image push",
        &["images push"],
        "Envia imagem para registry",
        "M",
        &["images.push"],
        &["id", "destination"],
        &["--destination|-|value|Destino"],
        true,
        false,
    ));
    add(entry(
        "image.tag",
        "image tag",
        &["images tag"],
        "Marca imagem",
        "M",
        &["images.tag"],
        &["id", "repo", "tag?"],
        &["--repo|-|value|Repositório", "--tag|-|value|Tag"],
        false,
        false,
    ));
    add(entry(
        "image.untag",
        "image untag",
        &["images untag"],
        "Remove tag da imagem",
        "M",
        &["images.untag"],
        &["id", "repo", "tag?"],
        &["--repo|-|value|Repositório", "--tag|-|value|Tag"],
        false,
        false,
    ));
    add(entry(
        "image.rm",
        "image rm",
        &["image remove", "images rm", "images remove"],
        "Remove imagens",
        "D",
        &["images.remove"],
        &["ids*"],
        &["--force|-f|bool|Força remoção"],
        false,
        false,
    ));
    add(entry(
        "image.prune",
        "image prune",
        &["images prune"],
        "Remove imagens não utilizadas",
        "D",
        &["images.prune"],
        &[],
        &["--all|-a|bool|Remove todas não usadas"],
        false,
        false,
    ));
    add(entry(
        "image.export",
        "image export",
        &["images export"],
        "Exporta imagem para tar",
        "M",
        &["images.export"],
        &["id", "path"],
        &[],
        false,
        false,
    ));
    add(entry(
        "image.load",
        "image load",
        &["images load"],
        "Carrega imagem de tar",
        "M",
        &["images.load"],
        &["path"],
        &[],
        false,
        false,
    ));

    // Volumes
    add(entry(
        "volume.ls",
        "volume ls",
        &["volume list", "volumes", "volumes ls", "volumes list"],
        "Lista volumes",
        "R",
        &["volumes.list"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "volume.create",
        "volume create",
        &["volumes create"],
        "Cria volume",
        "M",
        &["volumes.create"],
        &["name?"],
        &[
            "--driver|-|value|Driver",
            "--label|-|value|Label K=V (repetível)",
            "--option|-|value|Opção K=V (repetível)",
        ],
        false,
        false,
    ));
    add(entry(
        "volume.rm",
        "volume rm",
        &["volume remove", "volumes rm", "volumes remove"],
        "Remove volumes",
        "D",
        &["volumes.remove"],
        &["names*"],
        &["--force|-f|bool|Força remoção"],
        false,
        false,
    ));
    add(entry(
        "volume.prune",
        "volume prune",
        &["volumes prune"],
        "Remove volumes não usados",
        "D",
        &["volumes.prune"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "volume.clone",
        "volume clone",
        &["volumes clone"],
        "Clona volume",
        "M",
        &["volumes.clone"],
        &["source", "destination"],
        &[],
        false,
        false,
    ));
    add(entry(
        "volume.export",
        "volume export",
        &["volumes export"],
        "Exporta volume para arquivo",
        "M",
        &["volumes.export"],
        &["name", "path"],
        &[],
        false,
        false,
    ));
    add(entry(
        "volume.import",
        "volume import",
        &["volumes import"],
        "Importa arquivo para volume",
        "M",
        &["volumes.import"],
        &["name", "path"],
        &["--force|-f|bool|Sobrescreve"],
        false,
        false,
    ));
    add(entry(
        "volume.import-host",
        "volume import-host",
        &["volumes import-host"],
        "Importa diretório do host para volume",
        "M",
        &["volumes.importHostPath"],
        &["name", "source"],
        &[],
        false,
        false,
    ));

    // Redes
    add(entry(
        "network.ls",
        "network ls",
        &["network list", "networks", "networks ls", "networks list"],
        "Lista redes",
        "R",
        &["networks.list"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "network.create",
        "network create",
        &["networks create"],
        "Cria rede",
        "M",
        &["networks.create"],
        &["name"],
        &[
            "--driver|-|value|Driver",
            "--subnet|-|value|Subnet CIDR",
            "--gateway|-|value|Gateway",
            "--ipv6|-|bool|Habilita IPv6",
            "--label|-|value|Label K=V (repetível)",
        ],
        false,
        false,
    ));
    add(entry(
        "network.rm",
        "network rm",
        &["network remove", "networks rm", "networks remove"],
        "Remove redes",
        "D",
        &["networks.remove"],
        &["names*"],
        &["--force|-f|bool|Força remoção"],
        false,
        false,
    ));
    add(entry(
        "network.connect",
        "network connect",
        &["networks connect"],
        "Conecta container a uma rede",
        "M",
        &["networks.connect"],
        &["network", "container"],
        &["--alias|-|value|Alias DNS (repetível)"],
        false,
        false,
    ));
    add(entry(
        "network.disconnect",
        "network disconnect",
        &["networks disconnect"],
        "Desconecta container de uma rede",
        "M",
        &["networks.disconnect"],
        &["network", "container"],
        &[],
        false,
        false,
    ));

    // Pods
    add(entry(
        "pod.ls",
        "pod ls",
        &["pod list", "pods", "pods ls", "pods list"],
        "Lista pods do Podman",
        "R",
        &["pods.list"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "pod.create",
        "pod create",
        &["pods create"],
        "Cria pod",
        "M",
        &["pods.create"],
        &["name"],
        &["--label|-|value|Label K=V (repetível)"],
        false,
        false,
    ));
    for (verb, rpc, summary) in [
        ("start", "pods.start", "Inicia pod"),
        ("stop", "pods.stop", "Para pod"),
        ("restart", "pods.restart", "Reinicia pod"),
    ] {
        let cmd = format!("pod {verb}");
        let alias = format!("pods {verb}");
        add(entry(
            &format!("pod.{verb}"),
            &cmd,
            &[alias.as_str()],
            summary,
            "M",
            &[rpc],
            &["id"],
            &[],
            false,
            false,
        ));
    }
    add(entry(
        "pod.rm",
        "pod rm",
        &["pod remove", "pods rm", "pods remove"],
        "Remove pod",
        "D",
        &["pods.remove"],
        &["id"],
        &["--force|-f|bool|Força remoção"],
        false,
        false,
    ));

    // Compose
    add(entry(
        "compose.ls",
        "compose ls",
        &["compose list"],
        "Lista projetos Compose",
        "R",
        &["compose.projects.list"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "compose.up",
        "compose up",
        &[],
        "Sobe projeto Compose",
        "M",
        &["compose.up"],
        &["projectPath"],
        &[
            "--detach|-d|bool|Modo destacado (default)",
            "--no-detach|-|bool|Roda em foreground",
            "--file|-f|value|Arquivo Compose",
            "--service|-s|value|Serviço específico (repetível)",
        ],
        true,
        false,
    ));
    add(entry(
        "compose.down",
        "compose down",
        &[],
        "Derruba projeto Compose",
        "D",
        &["compose.down"],
        &["projectPath"],
        &["--volumes|-v|bool|Remove volumes"],
        false,
        false,
    ));
    for (verb, summary) in [
        ("restart", "Reinicia serviços do projeto"),
        ("stop", "Para serviços do projeto"),
        ("start", "Inicia serviços do projeto"),
    ] {
        let cmd = format!("compose {verb}");
        let rpc = format!("compose.{verb}");
        add(entry(
            &format!("compose.{verb}"),
            &cmd,
            &[],
            summary,
            "M",
            &[rpc.as_str()],
            &["projectPath"],
            &["--service|-|value|Serviço específico"],
            false,
            false,
        ));
    }
    add(entry(
        "compose.logs",
        "compose logs",
        &[],
        "Logs de projeto/serviço Compose",
        "R",
        &["compose.logs.subscribe"],
        &["project"],
        &[
            "--service|-|value|Serviço",
            "--tail|-|value|Últimas N linhas",
            "--follow|-f|bool|Acompanha (limitado por --for)",
        ],
        true,
        false,
    ));

    // Builds
    add(entry(
        "build.create",
        "build create",
        &["build", "builds"],
        "Inicia build de imagem",
        "M",
        &["builds.start"],
        &["context"],
        &[
            "--tag|-t|value|Tag da imagem (obrigatória)",
            "--file|-f|value|Dockerfile",
            "--build-arg|-|value|Build arg K=V (repetível)",
            "--platform|-|value|Plataforma (repetível)",
            "--trigger|-|value|Origem do build",
        ],
        true,
        false,
    ));
    add(entry(
        "build.ls",
        "build ls",
        &["build list", "builds ls", "builds list"],
        "Lista builds",
        "R",
        &["builds.list"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "build.get",
        "build get",
        &["builds get"],
        "Detalhes de build",
        "R",
        &["builds.get"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "build.logs",
        "build logs",
        &["builds logs"],
        "Logs de build",
        "R",
        &["builds.logs", "builds.get"],
        &["id"],
        &[
            "--tail|-|value|Últimas N linhas",
            "--follow|-f|bool|Acompanha (limitado por --for)",
        ],
        true,
        false,
    ));
    add(entry(
        "build.cancel",
        "build cancel",
        &["builds cancel"],
        "Cancela build",
        "M",
        &["builds.cancel"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "build.rm",
        "build rm",
        &["build remove", "builds rm", "builds remove"],
        "Remove registro/artefato de build",
        "D",
        &["builds.remove"],
        &["id"],
        &[],
        false,
        false,
    ));

    // Machines
    add(entry(
        "machine.distros",
        "machine distros",
        &["machines distros"],
        "Lista distros suportadas",
        "R",
        &["machines.distros"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "machine.ls",
        "machine ls",
        &["machine list", "machines ls", "machines list"],
        "Lista máquinas virtuais",
        "R",
        &["machines.list"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "machine.get",
        "machine get",
        &[
            "machine info",
            "machine inspect",
            "machines get",
            "machines info",
        ],
        "Detalhes de uma máquina",
        "R",
        &["machines.get"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "machine.create",
        "machine create",
        &["machines create"],
        "Cria máquina virtual (operação longa; use --wait)",
        "M",
        &["machines.create"],
        &["distro", "name"],
        &[
            "--version|-|value|Versão da distro",
            "--arch|-|value|Arquitetura amd64/arm64",
            "--cpus|-|value|CPUs",
            "--memory|-|value|Memória (ex.: 4G)",
            "--disk|-|value|Disco (ex.: 20G)",
            "--user|-|value|Usuário",
            "--password-stdin|-|bool|Lê senha do stdin (nunca argv)",
            "--user-data|-|value|cloud-init user-data",
            "--mount|-|value|Mount source:target[:ro] (repetível)",
            "--isolate-network|-|bool|Isola rede",
            "--forward-ssh-agent|-|bool|Encaminha SSH agent",
            "--isolated|-|bool|Modo isolado",
        ],
        false,
        false,
    ));
    for (verb, rpc, summary, risk, flags) in [
        ("start", "machines.start", "Inicia máquina", "M", &[][..]),
        (
            "stop",
            "machines.stop",
            "Para máquina",
            "M",
            &["--force|-f|bool|Força parada"][..],
        ),
        (
            "restart",
            "machines.restart",
            "Reinicia máquina",
            "M",
            &["--force|-f|bool|Força reinício"][..],
        ),
        (
            "delete",
            "machines.delete",
            "Remove máquina",
            "D",
            &["--force|-f|bool|Força remoção"][..],
        ),
    ] {
        let cmd = format!("machine {verb}");
        let alias = format!("machines {verb}");
        add(entry(
            &format!("machine.{verb}"),
            &cmd,
            &[alias.as_str()],
            summary,
            risk,
            &[rpc],
            &["id"],
            flags,
            false,
            false,
        ));
    }
    add(entry(
        "machine.rename",
        "machine rename",
        &["machines rename"],
        "Renomeia máquina",
        "M",
        &["machines.rename"],
        &["id", "name"],
        &[],
        false,
        false,
    ));
    add(entry(
        "machine.clone",
        "machine clone",
        &["machines clone"],
        "Clona máquina (operação longa; use --wait)",
        "M",
        &["machines.clone"],
        &["id", "name"],
        &[],
        false,
        false,
    ));
    add(entry(
        "machine.update",
        "machine update",
        &["machines update"],
        "Atualiza CPU/memória/disco/ssh agent",
        "M",
        &["machines.update"],
        &["id"],
        &[
            "--cpus|-|value|CPUs",
            "--memory|-|value|Memória",
            "--disk|-|value|Disco",
            "--forward-agent|-|bool|Liga encaminhamento SSH agent",
            "--no-forward-agent|-|bool|Desliga encaminhamento SSH agent",
        ],
        false,
        false,
    ));
    add(entry(
        "machine.default",
        "machine default",
        &["machines default"],
        "Lê ou define a máquina padrão",
        "M",
        &["machines.default"],
        &["name?"],
        &[],
        false,
        false,
    ));
    add(entry(
        "machine.logs",
        "machine logs",
        &["machines logs"],
        "Logs do console da máquina",
        "R",
        &["machines.logs"],
        &["id"],
        &["--tail|-|value|Últimas N linhas"],
        true,
        false,
    ));
    add(entry(
        "machine.console",
        "machine console",
        &["machines console"],
        "Console serial (leitura; --no-follow usa console.read)",
        "R",
        &["machines.console", "machines.console.read"],
        &["id"],
        &[
            "--tail-bytes|-|value|Bytes finais",
            "--no-follow|-|bool|Leitura one-shot",
            "--follow|-f|bool|Acompanha (limitado por --for)",
        ],
        true,
        false,
    ));
    add(entry(
        "machine.ssh",
        "machine ssh",
        &["ssh", "machines ssh"],
        "Abre SSH/executa comando one-shot na máquina",
        "M",
        &["machines.ssh", "machines.exec"],
        &["id", "command*"],
        &[],
        false,
        true,
    ));
    add(entry(
        "machine.run",
        "machine run",
        &["machine exec", "machines run", "machines exec"],
        "Executa comando one-shot não-TTY na máquina",
        "M",
        &["machines.exec"],
        &["id", "command*"],
        &[
            "--user|-|value|Usuário",
            "--workdir|-|value|Diretório",
            "--stdin|-|bool|Envia stdin",
            "--stdin-text|-|value|Texto para stdin sem ler o processo",
        ],
        false,
        false,
    ));
    add(entry(
        "machine.files.ls",
        "machine files ls",
        &["machines files ls"],
        "Lista arquivos na máquina",
        "R",
        &["machines.files.list"],
        &["id"],
        &["--path|-|value|Caminho remoto"],
        false,
        false,
    ));
    add(entry(
        "machine.files.download",
        "machine files download",
        &["machine pull", "machines files download"],
        "Baixa arquivo da máquina",
        "M",
        &["machines.files.download"],
        &["id", "path"],
        &[
            "--output|-o|value|Destino local",
            "--destination|-|value|Destino local",
        ],
        false,
        false,
    ));
    add(entry(
        "machine.files.upload",
        "machine files upload",
        &["machine push", "machines files upload"],
        "Envia arquivo para a máquina",
        "M",
        &["machines.files.upload"],
        &["id", "source", "path"],
        &[
            "--source|-|value|Origem local",
            "--path|-|value|Destino remoto",
        ],
        false,
        false,
    ));
    add(entry(
        "machine.stats",
        "machine stats",
        &["machines stats"],
        "Métricas de CPU/memória/rede/disco da máquina",
        "R",
        &["machines.stats"],
        &["id"],
        &["--once|-|bool|Uma amostra", "--interval|-|value|Intervalo"],
        true,
        false,
    ));
    add(entry(
        "machine.port.ls",
        "machine port ls",
        &["machines ports list"],
        "Lista portas encaminhadas da máquina",
        "R",
        &["machines.ports.list"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "machine.port.add",
        "machine port add",
        &["machine port set"],
        "Adiciona porta encaminhada (lê portas e chama ports.set)",
        "M",
        &["machines.ports.list", "machines.ports.set"],
        &["id"],
        &[
            "--host|-|value|Porta no host",
            "--guest|-|value|Porta no guest",
            "--udp|-|bool|UDP",
            "--lan|-|bool|Expõe na LAN",
            "--label|-|value|Rótulo",
        ],
        false,
        false,
    ));
    add(entry(
        "machine.port.rm",
        "machine port rm",
        &["machine port remove"],
        "Remove porta encaminhada",
        "M",
        &["machines.ports.list", "machines.ports.set"],
        &["id", "port"],
        &[],
        false,
        false,
    ));
    add(entry(
        "machine.port.set",
        "machine port set",
        &["machines ports set"],
        "Substitui a lista completa de portas encaminhadas",
        "M",
        &["machines.ports.set"],
        &["id"],
        &[
            "--port|-|value|porta host:guest[/proto][@lan] (repetível)",
            "--label|-|value|Rótulo da porta correspondente (repetível)",
        ],
        false,
        false,
    ));
    add(entry(
        "machine.snapshot.ls",
        "machine snapshot ls",
        &["machines snapshots list"],
        "Lista snapshots de disco",
        "R",
        &["machines.snapshots.list"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "machine.snapshot.create",
        "machine snapshot create",
        &["machines snapshots create"],
        "Cria snapshot de disco",
        "M",
        &["machines.snapshots.create"],
        &["id", "name"],
        &[],
        false,
        false,
    ));
    add(entry(
        "machine.snapshot.restore",
        "machine snapshot restore",
        &["machines snapshots restore"],
        "Restaura snapshot de disco (descarta estado atual)",
        "D",
        &["machines.snapshots.restore"],
        &["id", "name"],
        &[],
        false,
        false,
    ));
    add(entry(
        "machine.snapshot.rm",
        "machine snapshot rm",
        &["machine snapshot remove", "machines snapshots remove"],
        "Remove snapshot",
        "D",
        &["machines.snapshots.remove"],
        &["id", "name"],
        &[],
        false,
        false,
    ));
    add(entry(
        "machine.export",
        "machine export",
        &["machines export"],
        "Exporta máquina para arquivo (operação longa; use --wait)",
        "M",
        &["machines.export"],
        &["id", "path"],
        &["--force|-f|bool|Sobrescreve destino"],
        false,
        false,
    ));
    add(entry(
        "machine.import",
        "machine import",
        &["machines import"],
        "Importa máquina de arquivo (operação longa; use --wait)",
        "M",
        &["machines.import"],
        &["path"],
        &[
            "--name|-|value|Nome da nova máquina",
            "--force|-f|bool|Substitui máquina existente",
        ],
        false,
        false,
    ));
    for (sub, verb, rpc, summary, risk) in [
        (
            "serial",
            "list",
            "machines.serial.list",
            "Lista portas seriais",
            "R",
        ),
        (
            "serial",
            "attach",
            "machines.serial.attach",
            "Anexa porta serial",
            "M",
        ),
        (
            "serial",
            "detach",
            "machines.serial.detach",
            "Desanexa porta serial",
            "M",
        ),
        (
            "usb",
            "list",
            "machines.usb.list",
            "Lista dispositivos USB",
            "R",
        ),
        (
            "usb",
            "attach",
            "machines.usb.attach",
            "Anexa dispositivo USB",
            "M",
        ),
        (
            "usb",
            "detach",
            "machines.usb.detach",
            "Desanexa dispositivo USB",
            "M",
        ),
        ("audio", "on", "machines.audio.set", "Liga áudio", "M"),
        ("audio", "off", "machines.audio.set", "Desliga áudio", "M"),
    ] {
        let cmd = format!("machine {sub} {verb}");
        let args: &[&str] = match (sub, verb) {
            ("serial", "list") | ("usb", "list") | ("audio", "on") | ("audio", "off") => &["id"],
            ("serial", "attach") | ("serial", "detach") => &["id", "path"],
            ("usb", "attach") | ("usb", "detach") => &["id", "bus", "address"],
            _ => &["id"],
        };
        add(entry(
            &format!("machine.{sub}.{verb}"),
            &cmd,
            &[],
            summary,
            risk,
            &[rpc],
            args,
            &[],
            false,
            false,
        ));
    }

    // Port-forward
    add(entry(
        "port-forward.start",
        "port-forward start",
        &[],
        "Inicia port-forward de pod/serviço Kubernetes",
        "M",
        &["k8s.portforward.start"],
        &["namespace", "pod", "ports"],
        &["--resource|-|value|pod ou service (default pod)"],
        false,
        false,
    ));
    add(entry(
        "port-forward.ls",
        "port-forward ls",
        &["port-forward list"],
        "Lista port-forwards",
        "R",
        &["k8s.portforward.list"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "port-forward.stop",
        "port-forward stop",
        &[],
        "Encerra port-forward",
        "M",
        &["k8s.portforward.stop"],
        &["id"],
        &[],
        false,
        false,
    ));

    // Config/settings
    add(entry(
        "config.show",
        "config show",
        &["settings show", "settings"],
        "Exibe todas as configurações (redigidas)",
        "R",
        &["settings.get"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "config.get",
        "config get",
        &["settings get"],
        "Lê uma configuração",
        "R",
        &["settings.get"],
        &["key?"],
        &[],
        false,
        false,
    ));
    add(entry(
        "config.set",
        "config set",
        &["settings set"],
        "Define uma configuração",
        "M",
        &["settings.set"],
        &["key", "value"],
        &[],
        false,
        false,
    ));
    add(entry(
        "config.add",
        "config add",
        &["settings add"],
        "Adiciona item a uma lista de configuração",
        "M",
        &["settings.get", "settings.set"],
        &["key", "value"],
        &[],
        false,
        false,
    ));
    add(entry(
        "config.remove",
        "config remove",
        &["settings remove"],
        "Remove item de uma lista de configuração",
        "M",
        &["settings.get", "settings.set"],
        &["key", "value"],
        &[],
        false,
        false,
    ));
    add(entry(
        "config.reset",
        "config reset",
        &["settings reset"],
        "Restaura configurações padrão",
        "D",
        &["settings.reset"],
        &["key?"],
        &["--all|-|bool|Restaura todas as chaves"],
        false,
        false,
    ));
    add(entry(
        "config.schema",
        "config schema",
        &["settings schema"],
        "Schema de configurações",
        "R",
        &["settings.schema"],
        &[],
        &[],
        false,
        false,
    ));

    // Context
    add(entry(
        "context.ls",
        "context ls",
        &["context list", "contexts ls", "contexts list"],
        "Lista contextos locais",
        "R",
        &[],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "context.get",
        "context get",
        &["contexts get"],
        "Detalhes de um contexto",
        "R",
        &[],
        &["name?"],
        &[],
        false,
        false,
    ));
    add(entry(
        "context.use",
        "context use",
        &["contexts use"],
        "Seleciona contexto local",
        "M",
        &[],
        &["name"],
        &["--socket|-|value|Socket do contexto (cria/atualiza)"],
        false,
        false,
    ));
    add(entry(
        "context.test",
        "context test",
        &["contexts test"],
        "Testa handshake `system.hello` no contexto",
        "R",
        &["system.hello"],
        &["name?"],
        &[],
        false,
        false,
    ));

    // Eventos / jobs / auditoria
    add(entry(
        "event.subscribe",
        "event subscribe",
        &["events subscribe", "events"],
        "Assina eventos do engine por janela limitada (--for)",
        "R",
        &["events.subscribe"],
        &[],
        &[
            "--types|-|value|Tipos separados por vírgula (repetível)",
            "--since|-|value|Início",
        ],
        true,
        false,
    ));
    add(entry(
        "job.ls",
        "job ls",
        &[
            "job list",
            "jobs ls",
            "jobs list",
            "operations ls",
            "operations list",
        ],
        "Lista operações/jobs",
        "R",
        &["operations.list", "jobs.list"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "job.get",
        "job get",
        &["jobs get", "operations get"],
        "Detalhes de operação/job",
        "R",
        &["operations.get", "jobs.get"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "job.wait",
        "job wait",
        &["jobs wait", "operations wait"],
        "Aguarda operação/job terminar (respeita --timeout)",
        "R",
        &["operations.get", "jobs.get"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "job.cancel",
        "job cancel",
        &["jobs cancel", "operations cancel"],
        "Cancela operação/job",
        "M",
        &["operations.cancel", "jobs.cancel"],
        &["id"],
        &[],
        false,
        false,
    ));
    add(entry(
        "audit.ls",
        "audit ls",
        &["audit list"],
        "Consulta auditoria do daemon",
        "R",
        &["audit.query"],
        &[],
        &[
            "--since|-|value|Início",
            "--actor|-|value|Filtra por cliente/ator",
            "--result|-|value|Filtra por resultado",
        ],
        false,
        false,
    ));
    add(entry(
        "audit.export",
        "audit export",
        &[],
        "Exporta auditoria redigida",
        "R",
        &["audit.export"],
        &["path?"],
        &[
            "--output|-o|value|Arquivo de saída",
            "--since|-|value|Início",
            "--actor|-|value|Filtra por ator",
            "--result|-|value|Filtra por resultado",
        ],
        false,
        false,
    ));

    // Kube (opcional, paridade 0.1.8)
    add(entry(
        "kube.status",
        "kube status",
        &["k8s status"],
        "Estado do cluster k3s",
        "R",
        &["k8s.status"],
        &[],
        &["--cluster|-|value|Cluster"],
        false,
        false,
    ));
    add(entry(
        "kube.env",
        "kube env",
        &[],
        "Imprime KUBECONFIG do cluster",
        "R",
        &["k8s.status"],
        &[],
        &["--cluster|-|value|Cluster"],
        false,
        false,
    ));
    add(entry(
        "kube.context",
        "kube context",
        &[],
        "Lê/define contexto do kubeconfig isolado",
        "M",
        &["k8s.context.use"],
        &["context?"],
        &["--use|-|value|Contexto a usar"],
        false,
        false,
    ));
    add(entry(
        "kube.enable",
        "kube enable",
        &["kube start", "kube start"],
        "Habilita cluster k3s em VM dedicada (use --wait)",
        "M",
        &["k8s.enable"],
        &[],
        &[
            "--cpus|-|value|CPUs",
            "--memory|-|value|Memória",
            "--disk|-|value|Disco",
        ],
        false,
        false,
    ));
    add(entry(
        "kube.disable",
        "kube disable",
        &["kube stop"],
        "Desabilita cluster k3s",
        "D",
        &["k8s.disable"],
        &[],
        &["--force|-|bool|Força"],
        false,
        false,
    ));
    add(entry(
        "kube.reset",
        "kube reset",
        &[],
        "Reseta cluster k3s",
        "D",
        &["k8s.reset"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "kube.cancel",
        "kube cancel",
        &[],
        "Cancela job do k3s",
        "M",
        &["k8s.cancel"],
        &["jobId"],
        &[],
        false,
        false,
    ));
    add(entry(
        "kube.pods",
        "kube pods",
        &[],
        "Lista pods do cluster",
        "R",
        &["k8s.pods.list"],
        &[],
        &["--namespace|-|value|Namespace"],
        false,
        false,
    ));
    add(entry(
        "kube.services",
        "kube services",
        &[],
        "Lista serviços do cluster",
        "R",
        &["k8s.services.list"],
        &[],
        &["--namespace|-|value|Namespace"],
        false,
        false,
    ));
    add(entry(
        "kube.logs",
        "kube logs",
        &[],
        "Logs de pod/serviço do cluster",
        "R",
        &["k8s.logs.subscribe"],
        &["pod"],
        &[
            "--namespace|-|value|Namespace",
            "--container|-|value|Container",
            "--tail|-|value|Últimas N linhas",
            "--follow|-f|bool|Acompanha",
        ],
        true,
        false,
    ));
    add(entry(
        "kube.delete",
        "kube delete",
        &[],
        "Remove pod ou serviço do cluster",
        "D",
        &["k8s.pod.delete", "k8s.service.delete"],
        &["resource", "name"],
        &["--namespace|-|value|Namespace"],
        false,
        false,
    ));

    // Setup / update (paridade 0.1.8)
    add(entry(
        "setup.status",
        "setup status",
        &[],
        "Estado do onboarding/setup",
        "R",
        &["setup.status"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "setup.check",
        "setup check",
        &[],
        "Checagens de ambiente",
        "R",
        &["setup.check"],
        &[],
        &["--deep|-|bool|Checagem profunda"],
        false,
        false,
    ));
    add(entry(
        "setup.validate",
        "setup validate",
        &[],
        "Valida dependências do setup",
        "R",
        &["setup.validate"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "setup.apply",
        "setup apply",
        &[],
        "Aplica ação de setup via helper",
        "P",
        &["setup.apply"],
        &["action"],
        &["--components|-|value|Componentes (repetível)"],
        false,
        false,
    ));
    add(entry(
        "setup.remove-docker",
        "setup remove-docker",
        &[],
        "Remove Docker (opt-in destrutivo)",
        "D",
        &["setup.removeDocker"],
        &[],
        &[],
        false,
        false,
    ));
    add(entry(
        "setup.complete",
        "setup complete",
        &[],
        "Conclui onboarding",
        "M",
        &["setup.complete"],
        &[],
        &["--skipped|-|bool|Marca como pulado"],
        false,
        false,
    ));
    add(entry(
        "setup.cancel",
        "setup cancel",
        &[],
        "Cancela job de setup",
        "M",
        &["setup.cancel"],
        &["jobId"],
        &[],
        false,
        false,
    ));
    add(entry(
        "update.check",
        "update check",
        &["update --check"],
        "Verifica atualização assinada (exit 3 se houver nova)",
        "R",
        &["updates.check"],
        &[],
        &["--channel|-|value|Canal stable/beta"],
        false,
        false,
    ));
    add(entry(
        "update.status",
        "update status",
        &[],
        "Último estado de atualização",
        "R",
        &["updates.check"],
        &[],
        &["--channel|-|value|Canal stable/beta"],
        false,
        false,
    ));

    out
}

/// Catálogo completo legível por máquina (usado por `capabilities`, `schema` e MCP).
pub fn catalog() -> Value {
    let commands = commands();
    let global_flags: Vec<Value> = [
        "--json|-|bool|Envelope JSON canônico",
        "--format|-|value|table|text|json|jsonl|quiet",
        "--output|-o|value|Alias de --format",
        "--jsonl|-|bool|Streaming JSONL (event/progress/result/error)",
        "--quiet|-q|bool|Somente IDs/nomes",
        "--context|-|value|Contexto local",
        "--socket|-|value|Socket do daemon",
        "--no-input|-n|bool|Nunca pergunta (confirmação ausente = exit 2)",
        "--yes|-y|bool|Confirma operação destrutiva (não eleva privilégio)",
        "--dry-run|-|bool|Mostra plano sem executar mutação",
        "--wait|-|bool|Aguarda job terminar",
        "--no-wait|-|bool|Não aguarda job",
        "--timeout|-|value|Timeout RPC/espera (ex.: 30s, 500ms, 2m)",
        "--for|-|value|Limite de streams follow (ex.: 10s)",
        "--idempotency-key|-|value|Chave de idempotência",
        "--retries|-|value|Tentativas para erros retryable",
        "--max-output|-|value|Limite de saída em bytes",
        "--fields|-|value|Projeção de campos a,b",
        "--cursor|-|value|Paginação (offset/cursor)",
        "--limit|-|value|Limite de itens",
        "--filter|-|value|Filtro textual",
        "--verbose|-|bool|Logs de diagnóstico",
        "--trace|-|bool|Trace de chamadas RPC",
        "--color|-|value|never|auto|always",
        "--lang|-|value|pt-BR|en-US",
    ]
    .iter()
    .map(|spec| flag(spec))
    .collect();

    let mut counts = Map::new();
    for risk in ["R", "M", "D", "P"] {
        counts.insert(
            risk.to_string(),
            json!(commands
                .iter()
                .filter(|command| command["risk"] == json!(risk))
                .count()),
        );
    }
    json!({
        "schemaVersion": 1,
        "api": ENVELOPE_API,
        "daemonApi": API_VERSION,
        "cliVersion": env!("CARGO_PKG_VERSION"),
        "riskClasses": {
            "R": "read",
            "M": "mutate",
            "D": "destructive",
            "P": "privileged",
        },
        "globalFlags": global_flags,
        "totals": Value::Object(counts),
        "commands": commands,
    })
}

pub fn command_spec(query: &str) -> Option<Value> {
    let needle = query.trim().to_lowercase();
    let catalog = catalog();
    let commands = catalog.get("commands").and_then(Value::as_array)?;
    for command in commands {
        let id = command.get("id").and_then(Value::as_str).unwrap_or("");
        let path = command.get("command").and_then(Value::as_str).unwrap_or("");
        if id.eq_ignore_ascii_case(&needle) || path.eq_ignore_ascii_case(&needle) {
            return Some(command.clone());
        }
        if let Some(aliases) = command.get("aliases").and_then(Value::as_array) {
            if aliases
                .iter()
                .filter_map(Value::as_str)
                .any(|alias| alias.eq_ignore_ascii_case(&needle))
            {
                return Some(command.clone());
            }
        }
        if let Some(rpcs) = command.get("rpc").and_then(Value::as_array) {
            if rpcs
                .iter()
                .filter_map(Value::as_str)
                .any(|rpc| rpc.eq_ignore_ascii_case(&needle))
            {
                return Some(command.clone());
            }
        }
    }
    None
}

/// Traduz (id/comando, argumentos JSON) para um argv canônico aproximado.
/// Aceita posicionais por nome e flags do catálogo; útil para MCP/testes.
pub fn command_argv_for(command: &str, args: &Value) -> Option<Vec<String>> {
    let spec = command_spec(command)?;
    let path = spec.get("command").and_then(Value::as_str)?;
    let mut argv: Vec<String> = vec!["podstack".into()];
    argv.extend(path.split_whitespace().map(ToString::to_string));

    let arg_defs: Vec<String> = spec
        .get("positional")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.get("name").and_then(Value::as_str).map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let flag_defs: Vec<(String, String)> = spec
        .get("flags")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let name = item.get("name").and_then(Value::as_str)?.to_string();
                    let kind = if item
                        .get("takesValue")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        "value".to_string()
                    } else {
                        "bool".to_string()
                    };
                    Some((name, kind))
                })
                .collect()
        })
        .unwrap_or_default();

    let mut map = match args {
        Value::Object(map) => map.clone(),
        Value::Array(items) => {
            let mut map = Map::new();
            for (idx, value) in items.iter().enumerate() {
                if let Some(name) = arg_defs.get(idx) {
                    map.insert(name.clone(), value.clone());
                }
            }
            map
        }
        _ => Map::new(),
    };

    for name in &arg_defs {
        if let Some(value) = map.remove(name) {
            match value {
                Value::Array(items) => {
                    for item in items {
                        argv.push(value_to_arg(&item));
                    }
                }
                Value::Null => {}
                other => argv.push(value_to_arg(&other)),
            }
        }
    }

    for (flag_name, kind) in &flag_defs {
        let key = flag_name.trim_start_matches("--");
        let lookup = [key.to_string(), key.replace('-', "_"), key.replace('-', "")];
        let found = lookup.iter().find_map(|k| map.remove(k));
        if let Some(value) = found {
            if kind == "bool" {
                if value.as_bool().unwrap_or(false) {
                    argv.push(flag_name.clone());
                }
            } else {
                match value {
                    Value::Array(items) => {
                        for item in items {
                            argv.push(flag_name.clone());
                            argv.push(value_to_arg(&item));
                        }
                    }
                    Value::Null => {}
                    other => {
                        argv.push(flag_name.clone());
                        argv.push(value_to_arg(&other));
                    }
                }
            }
        }
    }
    argv.push("--json".into());
    Some(argv)
}

fn value_to_arg(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        other => serde_json::to_string(other).unwrap_or_default(),
    }
}

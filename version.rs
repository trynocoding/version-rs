use axum::extract::{Path, State};
use axum::{http::StatusCode, routing, Json, Router};
use futures::{pin_mut, StreamExt};
use k8s_openapi::api::apps::v1::Deployment;
use kube::runtime::{reflector, watcher, WatchStreamExt};
use kube::{Api, Client, ResourceExt};
use tracing::{debug, warn};

#[derive(serde::Serialize, Clone)]
struct Entry {
    container: String,
    name: String,
    namespace: String,
    version: String,
}
type Cache = reflector::Store<Deployment>;

// 练习 2：先保留每个提前返回，再逐处换成 ?。
#[allow(clippy::question_mark)]
fn deployment_to_entry(d: &Deployment) -> Option<Entry> {
    let name = d.name_any();
    let namespace = match d.namespace() {
        Some(ns) => ns,
        None => return None,
    };

    // 从借来的 Deployment 中读取字段，不能把整个 PodSpec 搬走。
    let pod = match &d.spec.template.spec {
        Some(spec) => spec,
        None => return None,
    };
    let first = match pod.containers.first() {
        Some(container) => container,
        None => return None,
    };
    let image = match &first.image {
        Some(value) => value,
        None => return None,
    };

    // 和上游一样只切第一个冒号，保留含仓库端口时的原有行为。
    let container: String;
    let version: String;
    match image.split_once(':') {
        Some((repo, tag)) => {
            container = repo.to_owned();
            version = tag.to_owned();
        }
        None => {
            container = image.to_owned();
            version = String::from("latest");
        }
    }

    let entry = Entry { container, name, namespace, version };
    Some(entry)
}

// 练习 1：把 filter_map 还原成循环，找出哪一行相当于 Go 的 append。
async fn get_versions(state: State<Cache>) -> Json<Vec<Entry>> {
    let store = state.0;
    let deployments = store.state();
    let mut entries: Vec<Entry> = Vec::new();

    for deployment in &deployments {
        let result = deployment_to_entry(deployment);
        match result {
            Some(entry) => entries.push(entry),
            None => continue,
        }
    }

    Json(entries)
}

#[derive(serde::Deserialize, Debug)]
struct EntryPath {
    name: String,
    namespace: String,
}

// 练习 3：查不到对象和对象无法转换，分别在哪一行退出？
async fn get_version(
    state: State<Cache>,
    path: Path<EntryPath>,
) -> Result<Json<Entry>, (StatusCode, &'static str)> {
    let store = state.0;
    let params = path.0;
    let key = reflector::ObjectRef::new(&params.name).within(&params.namespace);
    let not_found = (StatusCode::NOT_FOUND, "not found");

    let deployment = match store.get(&key) {
        Some(obj) => obj,
        None => return Err(not_found),
    };
    let entry = match deployment_to_entry(&deployment) {
        Some(value) => value,
        None => return Err(not_found),
    };

    Ok(Json(entry))
}

// 练习 4：后台任务负责不断取出下一项，reflector 在交出事件之前更新缓存。
async fn watch_deployments(api: Api<Deployment>, writer: reflector::store::Writer<Deployment>) {
    let events = watcher(api, Default::default());
    let reflected = reflector(writer, events);
    let objects = reflected.default_backoff().touched_objects();
    pin_mut!(objects);

    while let Some(result) = objects.next().await {
        match result {
            Ok(obj) => debug!("Saw {} in {}", obj.name_any(), obj.namespace().unwrap()),
            Err(err) => warn!("watcher error: {err}"),
        }
    }
}

async fn health() -> &'static str {
    "up"
}

fn routes(reader: Cache) -> Router {
    let app = Router::new();
    let app = app.route("/versions", routing::get(get_versions));
    let app = app.route("/versions/{namespace}/{name}", routing::get(get_version));
    let app = app.with_state(reader);
    let app = app.layer(tower_http::trace::TraceLayer::new_for_http());
    // 保持上游的顺序，健康检查不经过上面的日志层。
    app.route("/health", routing::get(health))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();
    let client = Client::try_default().await?;
    let api: Api<Deployment> = Api::all(client);

    let (reader, writer) = reflector::store();
    tokio::spawn(watch_deployments(api, writer));

    // 此处没有等待缓存完成第一次同步。
    let app = routes(reader);
    let listener = tokio::net::TcpListener::bind("0.0.0.0:8000").await?;
    axum::serve(listener, app.into_make_service()).await?;
    Ok(())
}

#[cfg(test)] mod version_tests;

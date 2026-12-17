use super::*;
use axum::body::to_bytes;
use axum::response::IntoResponse;
use kube::runtime::watcher::Event;

fn sample(name: &str, image: Option<&str>) -> Deployment {
    let mut d = Deployment::default();
    d.metadata.name = Some(name.into());
    d.metadata.namespace = Some("demo".into());
    let pod = d.spec.template.spec.get_or_insert_with(Default::default);
    pod.containers.push(Default::default());
    pod.containers[0].image = image.map(String::from);
    d
}

#[test]
fn image_cases() {
    for (image, container, version) in [
        ("web:v2", "web", "v2"),
        ("web", "web", "latest"),
        ("web:", "web", ""),
        ("host:5000/web:v2", "host", "5000/web:v2"),
    ] {
        let e = deployment_to_entry(&sample("app", Some(image))).unwrap();
        assert_eq!(e.container, container);
        assert_eq!(e.version, version);
        assert_eq!(e.name, "app");
        assert_eq!(e.namespace, "demo");
    }
}

#[test]
fn missing_fields() {
    let mut d = sample("app", Some("web:v1"));
    d.metadata.namespace = None;
    assert!(deployment_to_entry(&d).is_none());
    d.metadata.namespace = Some("demo".into());
    let mut pod = d.spec.template.spec.take().unwrap();
    assert!(deployment_to_entry(&d).is_none());
    pod.containers.clear();
    d.spec.template.spec = Some(pod);
    assert!(deployment_to_entry(&d).is_none());
}

async fn query(store: &Cache, name: &str) -> (StatusCode, String) {
    let path = EntryPath { name: name.into(), namespace: "demo".into() };
    let response = get_version(State(store.clone()), Path(path)).await.into_response();
    let status = response.status();
    let bytes = to_bytes(response.into_body(), 4096).await.unwrap();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

#[tokio::test]
async fn cache_window() {
    let (store, mut writer) = reflector::store();
    let good = sample("app", Some("web:v2"));
    let mut bad = sample("broken", None);
    let second = sample("second", Some("sidecar:v1"));
    bad.spec
        .template
        .spec
        .as_mut()
        .unwrap()
        .containers
        .extend(second.spec.template.spec.unwrap().containers);
    let missing = (StatusCode::NOT_FOUND, "not found".to_string());

    writer.apply_watcher_event(&Event::Init);
    writer.apply_watcher_event(&Event::InitApply(good.clone()));
    writer.apply_watcher_event(&Event::InitApply(bad.clone()));
    assert_eq!(query(&store, "app").await, missing);
    assert!(get_versions(State(store.clone())).await.0.is_empty());

    writer.apply_watcher_event(&Event::InitDone);
    assert_eq!(store.state().len(), 2);
    let Json(entries) = get_versions(State(store.clone())).await;
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].name, "app");
    assert_eq!(query(&store, "broken").await, missing);
    assert_eq!(query(&store, "absent").await, missing);
    assert_eq!(
        query(&store, "app").await,
        (
            StatusCode::OK,
            r#"{"container":"web","name":"app","namespace":"demo","version":"v2"}"#.into()
        )
    );

    writer.apply_watcher_event(&Event::Apply(sample("broken", Some("fixed"))));
    assert_eq!(query(&store, "broken").await.0, StatusCode::OK);
    writer.apply_watcher_event(&Event::Delete(good));
    assert_eq!(query(&store, "app").await, missing);
}

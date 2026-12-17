# version-rs

**Go 工程师的 Rust 源码陪读** · [从一个消失的 continue 开始](docs/ai/go-to-rust.md) · [复习 cache_window](docs/ai/cache-window.md) · [下载离线对照版](https://raw.githubusercontent.com/trynocoding/version-rs/refs/heads/learn/go-to-rust/docs/ai/go-to-rust.html)

当前分支 `learn/go-to-rust` 把循环、提前返回和后台任务展开。下载 HTML 后用浏览器打开，可以在原版、学习版和测试之间切换。先运行 `cargo test --locked cache_window`，无需 Kubernetes 集群。下方徽章及预构建镜像来自上游。

[![ci](https://github.com/kube-rs/version-rs/actions/workflows/ci.yml/badge.svg)](https://github.com/kube-rs/version-rs/actions/workflows/ci.yml)
[![docker image](https://img.shields.io/docker/pulls/clux/version.svg)](
https://hub.docker.com/r/clux/version/tags/)

An example kube deployment [reflector](https://docs.rs/kube/latest/kube/runtime/reflector/fn.reflector.html), [watcher stream](https://docs.rs/kube/latest/kube/runtime/trait.WatchStreamExt.html), and [axum](https://github.com/tokio-rs/axum) web server in [Rust](./version.rs). It exposes a simple version api for deployments on `/versions`.

## Usage
Clone the repo and either run locally or deploy into a cluster:

### Locally
Run against your current Kubernetes context:

```sh
cargo run
```

### In-Cluster
Apply [deployment.yaml](./deployment.yaml), then `kubectl port-forward service/version 8000:80`

### Api
Once running, the app will monitor the namespace of your context, and give you simplified version info on its web interface:

```sh
$ curl 0.0.0.0:8000/versions
[{"container":"clux/controller","name":"foo-controller","version":"latest"},{"container":"alpine","name":"debugger","version":"3.13"}]

$ curl 0.0.0.0:8000/versions/default/foo-controller
{"container":"clux/controller","name":"foo-controller","version":"latest"}
```

## Developing
- Locally against a cluster: `cargo run`
- In-cluster: edit and `tilt up` [*](https://tilt.dev/)
- Docker build: `just build`

NB: pushed images are `linux/amd64` only atm, but local docker build works on `linux/arm64` also.

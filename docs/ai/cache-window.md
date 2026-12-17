# 读懂 cache_window：两条缓存、一条版本记录，三种 404

[回到陪读目录](../../README.md) · [打开测试](../../version_tests.rs#L53-L93) · [打开业务代码](../../version.rs#L18-L102)

隔一段时间再读，先遮住后面的答案。第 75 行说缓存长度是 **2**，第 77 行说列表长度是 **1**，第 79、80 行又说，缓存里有的 `broken` 和从没放进去的 `absent` 都返回 **404**。哪几行决定了这些数字？

**只剩五分钟时**，先读第 68～80 行。画两列，一列写“现在能查到哪些 Deployment”，另一列写“哪些能转成 Entry”。碰到读不懂的语法，先在那一行旁边写下你猜它在做的事，再来核对。

在项目根目录运行，首次构建可能要下载依赖，无需集群。

```sh
cargo test --locked version_tests::cache_window -- --exact
```

## 1. 如果让我用 Go 写，我会在哪里打断点？

[测试入口](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version_tests.rs#L53-L93) 里的 `#[tokio::test]` 让 Tokio 驱动异步测试。先暂时把每个 `.await` 读成“等这次调用给我结果”。这里没有后台线程和测试争抢写入时机，事件按代码顺序手工投递。

下面是 Go 伪代码。只保留控制流，省略具体库的参数和返回值包装。

```go
store, writer := newStore()
writer.Init()
writer.InitApply(app)
writer.InitApply(broken)
// 断点 A：现在查 app 能看到吗？
writer.InitDone()
// 断点 B：直接读缓存，再走一次业务转换
for _, d := range store.List() {
    entry, ok := toEntry(d)
    if !ok { continue }
    entries = append(entries, entry)
}
writer.Apply(fixedBroken)
writer.Delete(app)
```

真实程序由 [后台任务](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version.rs#L104-L117) 取事件，[reflector](https://github.com/kube-rs/kube/blob/24f900ab1dc4f0372bc6fa9ebf17f93590a23026/kube-runtime/src/reflector/mod.rs#L119-L130) 在交出成功事件前更新缓存。测试从写入处接手，直接调用同一个 Writer 的方法。这样能停在 A 和 B 之间，不用靠 sleep 碰运气。

[第 55 行](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version_tests.rs#L53-L58) 的两个变量从哪里来？

```rust
let (store, mut writer) = reflector::store();
```

把类型推断和元组解构分开看，等价的展开写法如下。

```rust
let pair = reflector::store::<Deployment>();
let store = pair.0;
let mut writer = pair.1;
```

[构造函数](https://github.com/kube-rs/kube/blob/24f900ab1dc4f0372bc6fa9ebf17f93590a23026/kube-runtime/src/reflector/store.rs#L437-L445) 先建 writer，再从它取得 reader。后续写入方法接收 `&mut self`，所以 writer 需要 mut。store 只用 `&self` 读，但它能看到更新。[共享缓存和缓冲区](https://github.com/kube-rs/kube/blob/24f900ab1dc4f0372bc6fa9ebf17f93590a23026/kube-runtime/src/reflector/store.rs#L23-L38) 是两份不同的数据，多个[读取句柄](https://github.com/kube-rs/kube/blob/24f900ab1dc4f0372bc6fa9ebf17f93590a23026/kube-runtime/src/reflector/store.rs#L91-L101) 共享同一份可读缓存。把 `store.clone()` 递给处理函数不会冻结当下的内容。

## 2. 创建了三个 Deployment，为什么只写两个？

[第 56～66 行](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version_tests.rs#L56-L66) 的 `second` 只是借来构造第二个容器的样本。真正投递给 writer 的只有 good 和 bad。下表是内存里的测试数据，省略了无关字段。

| 变量 | 命名空间 / 名称 | 容器 0 的 image | 容器 1 的 image |
| --- | --- | --- | --- |
| good | demo/app | Some("web:v2") | 无此容器 |
| bad | demo/broken | None | Some("sidecar:v1") |

把那条很长的 `.extend(...)` 拆成三步。先找出 **谁还要继续用**，再看哪里借、哪里取走。

```rust
let bad_pod = bad.spec.template.spec.as_mut().unwrap();
let second_pod = second.spec.template.spec.unwrap();
bad_pod.containers.extend(second_pod.containers);
```

- bad 后面还要作为完整对象送给 writer。`as_mut()` 把 `Option<PodSpec>` 借成 `Option<&mut PodSpec>`，再拆出可修改的引用。改的是 bad 自己的容器列表。
- second 后面不再整体使用，可以移走它的 PodSpec。最后的 extend 像 Go 的 `append(dst, src...)`，这里直接消耗源 Vec。两个 unwrap 都依赖 sample 已经准备好 PodSpec。
- [第 69、91 行](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version_tests.rs#L68-L92) 有个呼应。InitApply 按值接收 good，但 Delete 还需要它，因此先传副本。外面的 `&` 借的是整个事件，阻止不了构造事件时移动对象。bad 后面没再用，当前测试可以省掉它的 clone。

<details>
<summary>如果卡在 sample，展开看它怎样从零创建对象</summary>

[第 6～14 行](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version_tests.rs#L6-L14) 从 `Deployment::default()` 开始。把 `Some(name.into())` 读作“把借来的名字转成对象自己保存的 String，再标为有值”。命名空间固定为 demo。

`get_or_insert_with(Default::default)` 相当于 Go 里先判断指针是否为空，空时创建，再返回能修改的对象。这里仅当 spec 为 None 时才调用默认构造函数，最后得到 `&mut PodSpec`。push 放入一个默认容器，所以下一行可以访问下标 0。

```rust
// 展开 image.map(String::from)
pod.containers[0].image = match image {
    Some(text) => Some(String::from(text)),
    None => None,
};
```

类型从 `Option<&str>` 变成 `Option<String>`。这里的 map 只转换有值的情况。最后单独一行 d 是返回值。样本只满足本测试用到的字段，未经过 API Server 校验。

</details>

## 3. 断点 A，已经写了两次，为什么查不到 app？

[第 68～75 行](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version_tests.rs#L68-L75) 中，先找唯一改变可见性的那一行。

```rust
writer.apply_watcher_event(&Event::Init);
writer.apply_watcher_event(&Event::InitApply(good.clone()));
writer.apply_watcher_event(&Event::InitApply(bad.clone()));
assert_eq!(query(&store, "app").await, missing);
assert!(get_versions(State(store.clone())).await.0.is_empty());

writer.apply_watcher_event(&Event::InitDone);
assert_eq!(store.state().len(), 2);
```

[代码核对] [Writer 的初始化分支](https://github.com/kube-rs/kube/blob/24f900ab1dc4f0372bc6fa9ebf17f93590a23026/kube-runtime/src/reflector/store.rs#L160-L183) 依次执行以下动作。Event 是枚举，Init 和 InitDone 不带对象，InitApply 携带一个对象。

| 执行后 | writer 的临时 buffer | reader 可见的 store |
| --- | --- | --- |
| Init | 空 | 空，首次同步尚无旧数据 |
| InitApply(good) | app | 空 |
| InitApply(bad) | app、broken | 空 |
| InitDone | 清理旧数据后为空 | app、broken |

关键在 `std::mem::swap`。Writer 持有写锁时把准备好的整份快照换进去。否则，一次要加载 1000 个对象时，读者可能把刚收到的前 300 个当成完整结果。**收到初始化事件和读者能看见对象，是两个时间点。**

第 71 行比较整个元组 `(404, "not found")`，第 72 行检查返回的列表为空。第 75 行绕过业务转换，直接数缓存里的对象。因此看到 404 时，先问这一轮是否已经完成初始化。[main](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version.rs#L133-L146) 在启动后台任务后没有等待首次同步，真实服务存在这样的时间窗口，具体持续多久未测。

## 4. 断点 B，哪一个 None 让循环继续？

打开 [转换函数](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version.rs#L20-L57) 和 [列表函数](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version.rs#L59-L74)，从 broken 开始单步走。容器列表非空，所以 first() 成功。第一个容器的 image 是 None，于是第 38 行从 **deployment_to_entry** 返回 None。没有任何代码去试第二个容器。

```rust
// 回到 get_versions
match result {
    Some(entry) => entries.push(entry),
    None => continue,
}
```

这个 continue 只跳过当前对象。app 的 web:v2 能拆出 web 和 v2，最后列表里只有 app。缓存里的 broken 没有被删除。现在再读[上游第 48 行](https://github.com/kube-rs/version-rs/blob/68f5bc1e74a0dd0df671dc048e5a392a0373bb85/version.rs#L46-L50)。

```rust
let data = store.state().iter().filter_map(|d| deployment_to_entry(d)).collect();
```

从右往左找，collect 要拿到整份结果，filter_map 决定每个对象贡献零条还是一条。把闭包里的 d 换成 broken，刚才的 continue 就找到了。

<details>
<summary>第 72 行的 .await.0 和第 76 行的 let Json(entries) 在拆什么？</summary>

[第 72～78 行](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version_tests.rs#L72-L78) 的两种写法都在取 Json 里的 Vec。先给每个中间值一个名字。

```rust
let state = State(store.clone());
let response = get_versions(state).await;
let entries = response.0;
// 最后两行也可以合并成原文的 let Json(entries) = get_versions(state).await;
```

State 把读取句柄包装成处理函数需要的参数。Json 是元组结构体，.0 取第一个字段。第 72 行马上检查 Vec 是否为空，第 76 行给 Vec 起名，后面继续检查数量和名称。第 90 行也有 .await.0，却取到状态码。先看被调用函数返回的类型。

</details>

## 5. 单查同样是 404，该在哪两行打断点？

[query](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version_tests.rs#L45-L51) 构造 demo 下的路径参数，手动包装 State 和 Path，等待 get_version 完成。into_response 把成功或失败结果转成响应。先保存状态码，再让 into_body 取走响应体，最多读 4096 字节，按 UTF-8 解码，返回 `(StatusCode, String)`。读取或解码失败会在 unwrap 处让测试失败。

[学习版 get_version](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version.rs#L82-L102) 的两次提前返回就是断点。第一处查对象，第二处做转换。拿[上游的双层 Some](https://github.com/kube-rs/version-rs/blob/68f5bc1e74a0dd0df671dc048e5a392a0373bb85/version.rs#L38-L44) 来对照。

```rust
if let Some(Some(e)) = store.get(&key).map(|d| deployment_to_entry(&d)) {
    return Ok(Json(e));
}
```

| InitDone 后的名字 | 查缓存 | map 结果 | [第 79～87 行](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version_tests.rs#L79-L87) 检查的响应 |
| --- | --- | --- | --- |
| absent | None | None，闭包没运行 | 404 和 not found |
| broken | Some(d) | Some(None) | 404 和 not found |
| app | Some(d) | Some(Some(e)) | 200 和完整 JSON |

这里 map 保留外层 Option，转换函数又返回一层 Option。Go 里先问 found、再问 ok 的两个判断都在。初始化未完成、对象不存在、对象无法转换都可能得到 404，前两种在查缓存时就已经走了同一个分支。

第 85 行用 Rust 原始字符串写预期 JSON，读法像 Go 的反引号。它逐字比较响应体，字段顺序和空白也会影响断言。

## 6. 最后两次写入为什么不用再发 InitDone？

[第 89～92 行](https://github.com/trynocoding/version-rs/blob/574ef3469a4201113e075e81b45d2afdd2e20a6d/version_tests.rs#L89-L92) 进入增量更新。[Apply 和 Delete](https://github.com/kube-rs/kube/blob/24f900ab1dc4f0372bc6fa9ebf17f93590a23026/kube-runtime/src/reflector/store.rs#L125-L159) 直接操作可读缓存。Apply 用同一个 demo/broken 键替换旧对象，首容器镜像变成 fixed。按转换代码，没有冒号时版本为 latest，但第 90 行只断言 **200**。Delete 用 good 找到 demo/app 并删除它，第 92 行又比较整个 404 元组。

[实验验证] 在临时副本给每次写入追加读取，得到下表。列表用名称表示，顺序不作保证。原测试仅包含其中部分断言，正常运行不会打印这张表。

| 写入后 | 可读缓存 | get_versions | app | broken |
| --- | --- | --- | --- | --- |
| 68 Init | 空 | 空 | 404 | 404 |
| 69 InitApply(app) | 空 | 空 | 404 | 404 |
| 70 InitApply(broken) | 空 | 空 | 404 | 404 |
| 74 InitDone | app、broken | app | 200 | 404 |
| 89 Apply(broken) | app、broken | app、broken | 200 | 200 |
| 91 Delete(app) | broken | broken | 404 | 200 |

## 7. 合上源码，预测第一条失败的断言

每题独立从原测试开始，先猜结果，再展开。三个变体都已在临时副本中运行，项目里的测试保持原样。

<details>
<summary>① 注释掉第 74 行的 InitDone。是查 app 失败，还是长度断言失败？</summary>

第 71、72 行本来就期待查不到，仍然通过。第一次失败在第 75 行，实际 left 为 0，预期 right 为 2。还没走到第 77 行。等待更久也不会改变这个结果，测试中只有我们手动驱动 Writer。

</details>

<details>
<summary>② 如果把 broken 的第二个容器挪到第一位，缓存长度和列表长度各是多少？</summary>

在第 65 行之后插入下面这一行。

```rust
bad.spec.template.spec.as_mut().unwrap().containers.swap(0, 1);
```

缓存长度仍为 2，列表也变成 2。原第 77 行的断言先失败，left 为 2，right 为 1。由此可以区分“遍历容器找第一个有镜像的容器”和“只查首容器”这两种解释。

</details>

<details>
<summary>③ 第 90 行后重新 Init，只投递一个 new。InitDone 前后分别能看到谁？</summary>

在第 91 行 Delete 之前插入以下代码。先看旧对象是否过早消失，再看新对象是否过早出现。

```rust
writer.apply_watcher_event(&Event::Init);
writer.apply_watcher_event(&Event::InitApply(sample("new", Some("v1"))));
assert_eq!(query(&store, "app").await.0, StatusCode::OK);
assert_eq!(query(&store, "new").await, missing);
writer.apply_watcher_event(&Event::InitDone);
assert_eq!(query(&store, "app").await, missing);
assert_eq!(query(&store, "new").await.0, StatusCode::OK);
```

四条断言均通过。重新 Init 只清空临时缓冲区，旧快照会留到交换时。若 InitDone 前 new 就可见，前面对初始化边界的解释就需要重查。

</details>

**带到下个项目的读法**：看到长链，先圈出状态写到哪里、什么时候对读取者可见，再找失败退出了哪一层。这里的 2 是可读对象数，1 是成功转换数。下次碰到两者不相等，沿着同一个输入追到第一个分叉点。

---

**复现边界**　学习版 `574ef3469a4201113e075e81b45d2afdd2e20a6d`，上游 `68f5bc1e74a0dd0df671dc048e5a392a0373bb85`，kube-runtime 5.3.0（源码链接固定到发布提交）。原测试单独运行通过。临时观测副本显式指定 `reflector::store::<Deployment>()` 以便推断类型。验证覆盖真实内存缓存及直接调用的处理函数。未测试真实 HTTP 路由、API Server 校验、网络重连或集群启动耗时。

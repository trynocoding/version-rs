# 我的 continue 去哪了？

在本地测试里，缓存里明明有两个 Deployment，直接调用 GET /versions 的处理函数却只列出一个。按名字查另一个，得到 404。你会先查缓存同步，还是先看哪一行把它跳过了？

把 [学习版](https://github.com/trynocoding/version-rs/blob/5055bb48d8a6878a5cbaa036d4a50022f64c87a4/version.rs#L59-L74) 和 [原版](https://github.com/kube-rs/version-rs/blob/68f5bc1e74a0dd0df671dc048e5a392a0373bb85/version.rs#L46-L50) 放在手边。今天只读第一节也可以。读完把答案折起来，能指出哪一行相当于 Go 的 continue，就可以收工。

**先跑一次**　切到 `learn/go-to-rust`，在项目根目录执行 `cargo test --locked cache_window`。首次构建需要下载依赖。测试用手工构造的对象直接调用处理函数，不需要集群。下文 Go 都是思路示意，Rust 局部片段放回对应函数阅读。

## 01　少掉的那条记录

先把转换函数当成黑盒。给它 app 会成功，给它 broken 会失败。假设先看到 broken，再看到 app（实际缓存遍历顺序不固定）。用 Go 写，你大概会这样处理。

```go
for _, d := range deployments {
    entry, ok := deploymentToEntry(d)
    if !ok { continue }
    entries = append(entries, entry)
}
```

打开学习版的 get_versions。先跳过函数签名，找你刚才写的三个动词，遍历、跳过、追加。

```rust
let mut entries: Vec<Entry> = Vec::new();
for deployment in &deployments {
    let result = deployment_to_entry(deployment);
    match result {
        Some(entry) => entries.push(entry),
        None => continue,
    }
}
```

Go 把值和 ok 分开交给你。这里的 Option 把两者放在一起。匹配 Some(entry) 时才拿得到 entry。遇到 None，entries 没变，循环继续。**如果把 continue 换成 break，按刚才假设的顺序还会有 app 吗？**

<details><summary>先回答，再展开看循环怎样缩成一行</summary>

不会。break 提前结束整个循环。原来只跳过当前项，循环尾部没有别的工作，所以可以只写成功分支。

```rust
for d in &deployments {
    if let Some(entry) = deployment_to_entry(d) {
        entries.push(entry);
    }
}
```

把循环体看作一道选择题，每次给一个 d，要么交出一个 Entry，要么什么都不交。filter_map 接受的正是这样的函数。先用一个有名字的变量保留中间结果。

```rust
let selected = deployments.iter().filter_map(|d| deployment_to_entry(d));
let entries: Vec<Entry> = selected.collect();
```

竖线里的 d 相当于 Go 匿名函数的形参。selected 还没有收集数据，collect 才驱动遍历，把每次 Some 里的值放进 Vec。把 deployments 换回 store.state()，再把两行合并，就读到了原版。

```rust
let data = store.state().iter().filter_map(|d| deployment_to_entry(d)).collect();
Json(data)
```

这里能省略类型，因为函数承诺返回 `Json<Vec<Entry>>`，最后的 Json(data) 反过来约束了 data。先读末行再往前看，有时比从左读到右省力。

</details>

**动手**　在学习版里只替换 for 循环为 if let 版本，再跑 cache_window。然后试着改成 filter_map。练习时不要改测试。你已经知道哪一条会消失了，下一步去找它在哪儿变成了 None。

## 02　一个问号会退出谁？

[测试里的 broken](https://github.com/trynocoding/version-rs/blob/5055bb48d8a6878a5cbaa036d4a50022f64c87a4/version_tests.rs#L54-L74) 有两个容器。第一个没有 image，第二个有 sidecar:v1。假如你写 Go，会取第一个容器，还是遍历到第一个有镜像的容器？先在 [学习版](https://github.com/trynocoding/version-rs/blob/5055bb48d8a6878a5cbaa036d4a50022f64c87a4/version.rs#L18-L57) 找有没有内层循环。

```go
if len(containers) == 0 { return Entry{}, false }
first := containers[0]
if first.Image == nil { return Entry{}, false } // 示意可缺省字段
```

现在读 [原版](https://github.com/kube-rs/version-rs/blob/68f5bc1e74a0dd0df671dc048e5a392a0373bb85/version.rs#L18-L30) 的第 22 行。先用手指遮住后半句。

```rust
let img = tpl.containers.get(0)?.image.as_ref()?;
```

**第一个问号遇到 broken 会退出吗？第二个呢？退出后还会处理 app 吗？**

<details><summary>沿着两个问号各走一次</summary>

第一个容器存在，所以第一个问号放行。第二个问号遇到 None，立即从 deployment_to_entry 返回 None。上一节的循环拿到这个结果，继续处理下一项。第二个容器从来没被访问。

试着在学习版把两个 match 依次缩短。先保留提前返回，再让问号接手。

```rust
let first = pod.containers.first()?;
let image = match first.image.as_ref() {
    Some(value) => value,
    None => return None,
};
// 上面的 match 可以继续缩成这一行
// let image = first.image.as_ref()?;
```

first 是借来的，你可以读它，不能把它的 String 拿走。as_ref() 让 `Option<String>` 以 `Option<&String>` 的形式供你查看。问号取到的也是引用。学习版 match &first.image 同样在借着看。到构造 Entry 时才需要能独立保存的字符串。

</details>

**再走一步**　学习版用 split_once，原版用 splitn(2, ':') 收集后匹配 [c, v] 或 [c]。用 Go 的 strings.SplitN 想一想，host:5000/web:v2 会切成哪两段？

<details><summary>用 image_cases 检查猜测</summary>

[测试](https://github.com/trynocoding/version-rs/blob/5055bb48d8a6878a5cbaa036d4a50022f64c87a4/version_tests.rs#L16-L30) 保留了一个上游局限。结果是 host 和 5000/web:v2。没有冒号才用 latest，web: 会得到空字符串。两种实现都只在第一个冒号切开，不能当成通用镜像解析器。这里刻意保留行为，方便判断改写是否改变了业务。

</details>

## 03　为什么单查要写两个 Some？

列表跳过 broken，单查却要给调用方一个明确答复。看 [学习版的两个 return](https://github.com/trynocoding/version-rs/blob/5055bb48d8a6878a5cbaa036d4a50022f64c87a4/version.rs#L82-L102)，先把它们翻译成 Go。

```go
d, found := store.Get(key)
if !found { return notFound }
entry, ok := deploymentToEntry(d)
if !ok { return notFound }
return json(entry)
```

[原版](https://github.com/kube-rs/version-rs/blob/68f5bc1e74a0dd0df671dc048e5a392a0373bb85/version.rs#L32-L44) 把两个关口放进了一个表达式。先把内外两层写到纸上，再猜 absent、broken、app 分别走到哪一层。

```rust
if let Some(Some(e)) = store.get(&key).map(|d| deployment_to_entry(&d)) {
    return Ok(Json(e));
}
```

<details><summary>把三个名字代进去</summary>

| 名字 | 查缓存 | map 后 | 响应 |
|---|---|---|---|
| absent | None | None，闭包没执行 | 404 |
| broken | Some(d) | Some(None) | 404 |
| app | Some(d) | Some(Some(e)) | 200 |

这里的 map 操作的是一个 Option。外层保留查找结果，内层来自转换函数。两个失败最后共用同一个 Err，所以只看 HTTP 状态码无法判断哪一步失败。要区分它们，可以在学习版两个提前返回处分别打断点。

把原版的 map 换成 and_then 会把两层压成一层，模式也要随之改成 Some(e)。如果只改方法名，编译器会提醒你多拆了一层。

</details>

<details><summary>函数签名挡住了我，State(store) 到底谁是变量？</summary>

从学习版的 state: `State<Cache>` 和 let store = state.0 开始。State 像只有一个字段的包装，.0 取第一个字段。可以先写 let State(store) = state，再把这个拆包动作挪到参数位置，就有了 State(store): `State<Cache>`。冒号右边是类型，左边把里面的值命名为 store。Path(p) 同理。

学习版把成功和失败的类型都写在 Result 里。原版的 impl IntoResponse 只对外承诺返回值可以转成响应。列表循环借到的是 `&Arc<Deployment>`，单查拿到的是 `Arc<Deployment>`（共享持有对象的指针），所以单查再加一个 &。传参时 Rust 能把两处引用都转换成函数需要的 &Deployment。

</details>

**动手**　把学习版两次 match 合并成一次 and_then，再跑 cache_window。接下来反过来想，假如确认转换会成功，单查仍然 404，还能查哪里？
## 04　后台已经启动，为什么还查不到 app？

回到 [学习版 main](https://github.com/trynocoding/version-rs/blob/5055bb48d8a6878a5cbaa036d4a50022f64c87a4/version.rs#L123-L147)。按 Go 的习惯，看到 go watch(...) 紧接着 ListenAndServe，就该问一句，谁在等第一次同步完成？

```rust
let (reader, writer) = reflector::store();
tokio::spawn(watch_deployments(api, writer));
let app = routes(reader);
```

reader 交给 HTTP 路由，writer 交给后台。调用 async 函数得到一份待执行的工作（Future），spawn 把它交给 Tokio 调度。这里没有等缓存就绪。[原版](https://github.com/kube-rs/version-rs/blob/68f5bc1e74a0dd0df671dc048e5a392a0373bb85/version.rs#L52-L82) 的 /health 也只返回 up。先猜一个具体结果，后台已经收到了 app 的初始化事件，但还没收到 InitDone，第一次单查会怎样？

<details><summary>跟一次写入，再读一次</summary>

[代码核对] 在 kube-runtime 5.3.0，[reflector](https://github.com/kube-rs/kube/blob/24f900ab1dc4f0372bc6fa9ebf17f93590a23026/kube-runtime/src/reflector/mod.rs#L119-L130) 对成功事件先调用 writer.apply_watcher_event，再交出事件。[写入分支](https://github.com/kube-rs/kube/blob/24f900ab1dc4f0372bc6fa9ebf17f93590a23026/kube-runtime/src/reflector/store.rs#L160-L183) 在 InitApply 时只写临时缓冲区，InitDone 才把它换进可读缓存。这样读者不会看到只装了一半的新快照。第一次同步前读到的是空缓存，再同步期间可能读到上一版。

[实验验证] [cache_window](https://github.com/trynocoding/version-rs/blob/5055bb48d8a6878a5cbaa036d4a50022f64c87a4/version_tests.rs#L54-L93) 手工投递事件。第一次 InitDone 前 app 返回 404、列表为空。InitDone 后 app 返回 200，broken 仍然 404。再给 broken 投递带镜像的 Apply，它也返回 200。最后 Delete 让 app 回到 404。查找和转换都得成功，才能拿到版本。

</details>

[学习版循环](https://github.com/trynocoding/version-rs/blob/5055bb48d8a6878a5cbaa036d4a50022f64c87a4/version.rs#L104-L117) 可以先读成 Go 的 for range。区别在于这里需要不断请求下一项，才能推动上游工作。pin_mut! 让这条异步流固定在原处供 next 使用，第一遍看到这里可以继续往下读。

```rust
while let Some(result) = objects.next().await {
    match result {
        Ok(obj) => debug!("Saw {} in {}", obj.name_any(), obj.namespace().unwrap()),
        Err(err) => warn!("watcher error: {err}"),
    }
}
```

外层 None 才是流结束。Some(Err(...)) 只代表这一项失败。原版 for_each 把循环体交给流执行，future::ready 把一次同步日志操作的结果包装成已经完成的 Future。即便你不在乎日志，也需要有代码持续消费这条流。

[代码核对] [默认退避](https://github.com/kube-rs/kube/blob/24f900ab1dc4f0372bc6fa9ebf17f93590a23026/kube-runtime/src/utils/watch_ext.rs#L20-L31) 控制失败后的等待，[watcher](https://github.com/kube-rs/kube/blob/24f900ab1dc4f0372bc6fa9ebf17f93590a23026/kube-runtime/src/watcher.rs#L831-L846) 在出错后下一次被轮询时尝试恢复。若把 warn 分支改成直接 return，就失去了下一次轮询。程序没有重启这个任务的逻辑。网络恢复时间没有实测。

**留一道没跑过的题**　[推演] 在 cache_window 的 Delete 之前再发一次 Init，只 InitApply 一个名为 new 的对象。先查 app 和 new，再发 InitDone，重新查这两个名字。预测两次各是谁返回 200。要推翻“读者看不到半份新快照”，只需在第二次 InitDone 之前读到 new。可用 query 和 assert_eq! 验证。

## 05　关掉讲解，再读原版

只看 [第 40 行](https://github.com/kube-rs/version-rs/blob/68f5bc1e74a0dd0df671dc048e5a392a0373bb85/version.rs#L38-L44) 和 [第 48 行](https://github.com/kube-rs/version-rs/blob/68f5bc1e74a0dd0df671dc048e5a392a0373bb85/version.rs#L47-L50)。给自己一张白纸，画出两个处理函数遇到 None 后下一步去哪。然后试着不看学习版，用两个提前返回和一个 for 写回来。

<details><summary>自查与复现实验</summary>

- 能指出哪个 None 让转换函数退出，哪个 None 让循环继续，就认出了隐藏的控制流。
- 能解释为什么缓存长度是 2、列表长度是 1，就找到了开头少掉的记录。broken 缺第一个容器的镜像，filter_map 跳过了它。
- 能举出同一个 404 的另一种原因，就能把这种读法迁移到下一个项目。下次遇到长链，先写出一个输入成功、一个输入失败时各自的下一行。

[实验验证] 在本地用 rustc 1.100.1、Cargo.lock 中的 kube-runtime 5.3.0、axum 0.8.9、Tokio 1.54.1，分别在只添加测试的上游版（44a9aa5）和学习版（5055bb4）执行第一条命令，image_cases、missing_fields、cache_window 均通过。

```sh
cargo test --offline --locked
git diff 68f5bc1 5055bb4 -- version.rs
```

离线运行需已有依赖。[测试入口](https://github.com/trynocoding/version-rs/blob/5055bb48d8a6878a5cbaa036d4a50022f64c87a4/version_tests.rs#L44-L53) 直接构造 State 和 Path，检查处理函数的返回结果。没有验证真实 HTTP 路由、集群事件或断网重连。上述缓存时序限于这里锁定的库实现，未依赖特定集群特性开关。

</details>


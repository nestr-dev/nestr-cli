//! Every list the API pages can be read to its end, and a page that isn't the end says
//! so: a footer in text mode, a `paging` notice on stderr under `-o json`. The mock
//! server pages like the API does, and the real binary runs against it.
use std::collections::HashMap;

use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const TOTAL: usize = 120;

/// Every command whose route pages by number, with the route it reads.
const PAGED: &[(&[&str], &str)] = &[
    (&["roles", "list"], "/workspaces/ws1/roles"),
    (&["circles", "list"], "/workspaces/ws1/circles"),
    (
        &["circles", "roles", "c1"],
        "/workspaces/ws1/circles/c1/roles",
    ),
    (
        &["circles", "projects", "c1"],
        "/workspaces/ws1/circles/c1/projects",
    ),
    (
        &["circles", "posts", "c1"],
        "/workspaces/ws1/circles/c1/posts",
    ),
    (
        &["circles", "tensions", "c1"],
        "/workspaces/ws1/circles/c1/tensions",
    ),
    (&["comments", "list", "n1"], "/nests/n1/posts"),
    (&["users", "roles", "u1"], "/workspaces/ws1/users/u1/roles"),
    (&["dm", "posts", "t1"], "/users/me/dm/t1/posts"),
    (&["search", "q"], "/workspaces/ws1/search"),
    (&["search", "q", "--in", "n1"], "/nests/n1/search"),
    (&["nests", "children", "n1"], "/nests/n1/children"),
    (&["projects", "list"], "/workspaces/ws1/projects"),
    (&["links", "list", "n1"], "/nests/n1/graph"),
    (&["workspaces", "list"], "/workspaces"),
    (&["tensions", "list", "n1"], "/nests/n1/tensions"),
    (&["tensions", "mine"], "/users/me/tensions"),
    (
        &["tensions", "awaiting-consent"],
        "/users/me/tensions/awaiting-my-consent",
    ),
];

fn query(req: &Request) -> HashMap<String, String> {
    req.url.query_pairs().into_owned().collect()
}

/// The rows of the page a request asks for, with the page number and size.
fn page_of(req: &Request, max: usize) -> (Vec<Value>, usize, usize) {
    let q = query(req);
    let num = |k: &str| {
        q.get(k)
            .and_then(|v| v.parse::<usize>().ok())
            .filter(|n| *n > 0)
    };
    let per = num("limit").unwrap_or(50).min(max);
    let page = num("page").unwrap_or(1);
    let rows = (0..TOTAL)
        .skip((page - 1) * per)
        .take(per)
        .map(|i| json!({"_id": format!("row{i:03}"), "title": format!("T{i}"), "body": "b"}))
        .collect();
    (rows, page, per)
}

fn paged_reply(req: &Request) -> ResponseTemplate {
    let (rows, page, per) = page_of(req, 50);
    ResponseTemplate::new(200).set_body_json(json!({
        "status": "success",
        "meta": {"per_page": per, "total": TOTAL, "page": page, "total_pages": TOTAL.div_ceil(per)},
        "data": rows,
    }))
}

async fn serve<R: wiremock::Respond + 'static>(route: &str, reply: R) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api{route}")))
        .respond_with(reply)
        .mount(&server)
        .await;
    server
}

/// Run `nestr -o <output> <args>` against the server; whether it succeeded, stdout and
/// stderr.
async fn run(server: &MockServer, output: &str, args: &[&str]) -> (bool, String, String) {
    let home = tempfile::tempdir().unwrap();
    let profiles = home.path().join(".nestr").join("profiles");
    std::fs::create_dir_all(&profiles).unwrap();
    std::fs::write(
        profiles.join("default.toml"),
        format!(
            "auth = \"api_key\"\ncredential_storage = \"file\"\nhost = \"{}\"\n\
             workspace_id = \"ws1\"\napi_key = \"test-key\"\n",
            server.uri()
        ),
    )
    .unwrap();
    let out = tokio::process::Command::new(env!("CARGO_BIN_EXE_nestr"))
        .args(["-o", output])
        .args(args)
        .env("NESTR_HOME", home.path())
        .env("NO_COLOR", "1")
        .env_remove("NESTR_API_KEY")
        .env_remove("NESTR_HOST")
        .env_remove("NESTR_PROFILE")
        .output()
        .await
        .unwrap();
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    (out.status.success(), text(&out.stdout), text(&out.stderr))
}

/// `run` for a command that has to succeed; stdout and stderr.
async fn nestr(server: &MockServer, output: &str, args: &[&str]) -> (String, String) {
    let (ok, stdout, stderr) = run(server, output, args).await;
    assert!(ok, "{args:?}: {stderr}");
    (stdout, stderr)
}

/// The `paging` notice on stderr, which must be the only thing there.
fn notice(stderr: &str) -> Option<Value> {
    let line = stderr.trim();
    (!line.is_empty()).then(|| {
        let v: Value = serde_json::from_str(line).unwrap_or_else(|e| panic!("{e}: {stderr}"));
        v["paging"].clone()
    })
}

fn with<'a>(args: &[&'a str], more: &[&'a str]) -> Vec<&'a str> {
    [args, more].concat()
}

/// Follow the notice's `next` flag from the first page until a page has none, and
/// return every id read.
async fn read_all(server: &MockServer, args: &[&str]) -> Vec<String> {
    let (mut ids, mut next) = (Vec::new(), String::new());
    for _ in 0..10 {
        let flags: Vec<&str> = next.split_whitespace().collect();
        let (stdout, stderr) = nestr(server, "json", &with(args, &flags)).await;
        let rows: Vec<Value> = serde_json::from_str(&stdout).unwrap();
        ids.extend(rows.iter().map(|r| r["_id"].as_str().unwrap().to_string()));
        match notice(&stderr) {
            Some(n) => next = n["next"].as_str().unwrap().to_string(),
            None => return ids,
        }
    }
    panic!("{args:?} never ended");
}

fn all_ids() -> Vec<String> {
    (0..TOTAL).map(|i| format!("row{i:03}")).collect()
}

#[tokio::test]
async fn every_paged_list_reads_to_the_end_in_json() {
    for (args, route) in PAGED {
        let server = serve(route, paged_reply).await;
        let (_, stderr) = nestr(&server, "json", args).await;
        assert_eq!(
            notice(&stderr).unwrap(),
            json!({"page":1,"totalPages":3,"total":120,"nextPage":2,"next":"--page 2"}),
            "{args:?}"
        );
        assert_eq!(read_all(&server, args).await, all_ids(), "{args:?}");
    }
}

#[tokio::test]
async fn every_paged_list_names_the_next_page_in_text() {
    for (args, route) in PAGED {
        let server = serve(route, paged_reply).await;
        let (stdout, stderr) = nestr(&server, "text", args).await;
        let footer = "page 1/3 · 120 total · --page 2 for more";
        assert!(stdout.trim_end().ends_with(footer), "{args:?}: {stdout}");
        assert_eq!(stderr, "", "{args:?}");

        let (stdout, _) = nestr(&server, "text", &with(args, &["--page", "3"])).await;
        assert!(
            stdout.trim_end().ends_with("page 3/3 · 120 total"),
            "{args:?}: {stdout}"
        );
    }
}

#[tokio::test]
async fn new_flags_send_limit_and_page() {
    for (args, route) in &PAGED[..9] {
        let server = serve(route, paged_reply).await;
        nestr(
            &server,
            "json",
            &with(args, &["--limit", "10", "--page", "2"]),
        )
        .await;
        let q = query(&server.received_requests().await.unwrap()[0]);
        assert_eq!((q["limit"].as_str(), q["page"].as_str()), ("10", "2"));
    }
}

#[tokio::test]
async fn an_empty_page_with_more_after_it_still_says_so() {
    // Rows the caller may not see are dropped after the server cut the page.
    let server = serve(
        "/workspaces/ws1/circles/c1/posts",
        ResponseTemplate::new(200).set_body_json(json!({
            "status":"success","data":[],
            "meta":{"per_page":50,"total":0,"page":1,"total_pages":2}
        })),
    )
    .await;
    let (stdout, _) = nestr(&server, "text", &["circles", "posts", "c1"]).await;
    assert!(stdout.contains("page 1/2 · --page 2 for more"), "{stdout}");
}

#[tokio::test]
async fn pages_are_asked_for_in_a_fixed_order() {
    async fn sort_sent(args: &[&str], route: &str) -> Option<String> {
        let server = serve(route, paged_reply).await;
        nestr(&server, "json", args).await;
        query(&server.received_requests().await.unwrap()[0]).remove("sort")
    }
    // The server sorts your tensions itself, and pages links from a stored list.
    let fixed = |route: &str| route.contains("me/tensions") || route.ends_with("/graph");
    for (args, route) in PAGED.iter().filter(|(_, r)| !fixed(r)) {
        let sort = sort_sent(args, route).await;
        assert_eq!(sort.as_deref(), Some("createdAt"), "{args:?}");
    }
    // An order that was asked for stays, and so does the server's own for a read filter.
    let search = "/workspaces/ws1/search";
    assert_eq!(sort_sent(&["search", "q Sort:title"], search).await, None);
    let sort = sort_sent(&["search", "q", "--sort", "title"], search).await;
    assert_eq!(sort.as_deref(), Some("title"));
    let args = ["nests", "children", "n1", "--search", "sort:due"];
    assert_eq!(sort_sent(&args, "/nests/n1/children").await, None);
    let args = ["comments", "list", "n1", "--unread"];
    assert_eq!(sort_sent(&args, "/nests/n1/posts").await, None);
}

#[tokio::test]
async fn comments_sort_is_sent_and_takes_a_leading_dash() {
    let server = serve("/nests/n1/posts", paged_reply).await;
    nestr(
        &server,
        "json",
        &["comments", "list", "n1", "--sort", "-createdAt"],
    )
    .await;
    let q = query(&server.received_requests().await.unwrap()[0]);
    assert_eq!(q["sort"], "-createdAt");
}

/// `count` matching rows on every page of a longer thread whose `meta` counts all posts.
fn filtered_reply(count: usize, per_page: usize) -> ResponseTemplate {
    let rows: Vec<Value> = (0..count)
        .map(|i| json!({"_id": format!("p{i}")}))
        .collect();
    ResponseTemplate::new(200).set_body_json(json!({
        "status":"success","data":rows,
        "meta":{"per_page":per_page,"total":TOTAL,"page":1,
                "total_pages":TOTAL.div_ceil(per_page),"unreadFiltered":true}
    }))
}

#[tokio::test]
async fn a_filtered_page_is_full_at_the_size_that_was_asked_for() {
    let args = ["comments", "list", "n1", "--unread", "--limit", "10"];
    let server = serve("/nests/n1/posts", filtered_reply(10, 10)).await;
    let (_, stderr) = nestr(&server, "json", &args).await;
    assert_eq!(notice(&stderr).unwrap()["next"], "--page 2");

    let server = serve("/nests/n1/posts", filtered_reply(9, 10)).await;
    assert_eq!(nestr(&server, "json", &args).await.1, "");
}

#[tokio::test]
async fn read_comments_sorted_newest_first_go_on_after_a_short_page() {
    let server = serve("/nests/n1/posts", filtered_reply(3, 50)).await;
    let args = ["comments", "list", "n1", "--read"];
    // Read comments come first by default, so there a short page is the last.
    assert_eq!(nestr(&server, "json", &args).await.1, "");

    let (_, stderr) = nestr(&server, "json", &with(&args, &["--sort", "-createdAt"])).await;
    assert_eq!(notice(&stderr).unwrap()["next"], "--page 2");
    let q = query(&server.received_requests().await.unwrap()[1]);
    assert_eq!(
        (q["unread"].as_str(), q["sort"].as_str()),
        ("false", "-createdAt")
    );
}

#[tokio::test]
async fn unread_comments_never_show_the_unfiltered_total() {
    let args = ["comments", "list", "n1", "--unread"];

    let server = serve("/nests/n1/posts", filtered_reply(50, 50)).await;
    let (stdout, _) = nestr(&server, "text", &args).await;
    assert!(stdout.contains("page 1 · --page 2 for more"), "{stdout}");
    assert!(!stdout.contains("120"), "{stdout}");
    let (_, stderr) = nestr(&server, "json", &args).await;
    assert_eq!(
        notice(&stderr).unwrap(),
        json!({"page":1,"unreadFiltered":true,"nextPage":2,"next":"--page 2"})
    );

    // Unread comments come first, so a short page holds the last of them.
    let server = serve("/nests/n1/posts", filtered_reply(3, 50)).await;
    let (stdout, _) = nestr(&server, "text", &args).await;
    assert!(!stdout.contains("page"), "{stdout}");
    assert!(notice(&nestr(&server, "json", &args).await.1).is_none());

    // Not so in another order: they may all be on a later page.
    let (_, stderr) = nestr(&server, "json", &with(&args, &["--sort", "createdAt"])).await;
    assert_eq!(notice(&stderr).unwrap()["next"], "--page 2");
}

#[tokio::test]
async fn dm_show_points_at_dm_posts_for_the_rest() {
    let server = serve(
        "/users/me/dm/t1",
        ResponseTemplate::new(200).set_body_json(json!({"status":"success","data":{
            "_id":"t1","title":"T",
            "posts": (0..50).map(|i| json!({"_id": format!("p{i}")})).collect::<Vec<_>>(),
            "postsMeta":{"per_page":50,"total":120,"page":1,"total_pages":3,"unreadFiltered":true}
        }})),
    )
    .await;
    for flag in ["--unread", "--read"] {
        let args = ["dm", "show", "t1", flag];
        let next = format!("nestr dm posts t1 {flag} --page 2");
        let (stdout, _) = nestr(&server, "text", &args).await;
        assert!(stdout.contains(&format!("{next} for more")), "{stdout}");
        let (_, stderr) = nestr(&server, "json", &args).await;
        assert_eq!(notice(&stderr).unwrap()["next"], next);
    }
}

/// `dm list` sends no `meta`, and filters `unread` after cutting the page. Here only
/// row 000 and row 110 are unread.
fn dm_list_reply(req: &Request) -> ResponseTemplate {
    let (mut rows, _, _) = page_of(req, 200);
    if query(req).get("unread").is_some_and(|u| u == "true") {
        rows.retain(|r| r["_id"] == "row000" || r["_id"] == "row110");
    }
    ResponseTemplate::new(200).set_body_json(json!({"status":"success","data":rows}))
}

#[tokio::test]
async fn dm_list_reads_to_the_end() {
    let server = serve("/users/me/dm", dm_list_reply).await;
    let (stdout, _) = nestr(&server, "text", &["dm", "list"]).await;
    assert!(stdout.contains("page 1 · --page 2 for more"), "{stdout}");
    assert_eq!(read_all(&server, &["dm", "list"]).await, all_ids());
    // The server's cap is 200, so this is everything and says nothing.
    let (_, stderr) = nestr(&server, "json", &["dm", "list", "--limit", "500"]).await;
    assert_eq!(stderr, "");
}

#[tokio::test]
async fn dm_list_unread_looks_past_a_page_the_filter_emptied() {
    let server = serve("/users/me/dm", dm_list_reply).await;
    assert_eq!(
        read_all(&server, &["dm", "list", "--unread"]).await,
        ["row000", "row110"]
    );
}

#[tokio::test]
async fn dm_list_unread_prints_nothing_when_the_look_ahead_fails() {
    let reply = |req: &Request| match query(req).get("unread") {
        Some(_) => dm_list_reply(req),
        None => ResponseTemplate::new(500),
    };
    let server = serve("/users/me/dm", reply).await;
    for output in ["text", "json"] {
        let (ok, stdout, _) = run(&server, output, &["dm", "list", "--unread"]).await;
        assert!(!ok);
        assert_eq!(stdout, "");
    }
}

#[tokio::test]
async fn dm_list_unread_keeps_the_look_aheads_notices_to_itself() {
    let reply = |req: &Request| {
        let from = query(req).get("unread").map_or("look-ahead", |_| "page");
        ResponseTemplate::new(200).set_body_json(json!({
            "status":"success","data":[{"_id":"t1"}],"warnings":[{"message":from}]
        }))
    };
    let server = serve("/users/me/dm", reply).await;
    let (_, stderr) = nestr(&server, "json", &["dm", "list", "--unread"]).await;
    assert!(stderr.contains(r#""message":"page""#), "{stderr}");
    assert!(stderr.contains(r#""next":"--page 2""#), "{stderr}");
    assert!(!stderr.contains("look-ahead"), "{stderr}");
}

#[tokio::test]
async fn notifications_say_when_the_page_is_full() {
    let reply = |req: &Request| {
        let q = query(req);
        let num = |k: &str, d: usize| q.get(k).map_or(d, |v| v.parse().unwrap());
        let rows: Vec<Value> = (0..230)
            .skip(num("skip", 0))
            .take(num("limit", 50).min(200))
            .map(|i| json!({"_id": format!("x{i}")}))
            .collect();
        ResponseTemplate::new(200).set_body_json(json!({"status":"success","data":rows}))
    };
    let server = serve("/users/me/notifications", reply).await;
    let list = ["notifications", "list"];
    let (stdout, _) = nestr(&server, "text", &list).await;
    assert!(
        stdout.contains("showing 1-50 · --skip 50 for more"),
        "{stdout}"
    );
    let (_, stderr) = nestr(&server, "json", &list).await;
    assert_eq!(
        notice(&stderr).unwrap(),
        json!({"skip":0,"nextSkip":50,"next":"--skip 50"})
    );
    // More than the server's 200 is cut to 200, and that still counts as a full page.
    let args = with(&list, &["--limit", "500"]);
    let (stdout, _) = nestr(&server, "text", &args).await;
    assert!(stdout.contains("--skip 200 for more"), "{stdout}");
    let (_, stderr) = nestr(&server, "json", &with(&args, &["--skip", "200"])).await;
    assert_eq!(stderr, "");
}

#[tokio::test]
async fn nest_activity_reads_on_with_before() {
    let reply = |req: &Request| {
        let last = query(req).get("before").is_some_and(|b| b == "cur1");
        let id = if last { "old" } else { "new" };
        let mut body = json!({
            "status":"success","meta":{"has_more":!last},
            "data":[{"_id": id, "id": id, "type":"update"}]
        });
        if !last {
            body["links"] = json!({"next":"https://example.com/api/nests/n1/activity?before=cur1"});
        }
        ResponseTemplate::new(200).set_body_json(body)
    };
    let server = serve("/nests/n1/activity", reply).await;
    let args = ["nests", "activity", "n1"];
    let (stdout, _) = nestr(&server, "text", &args).await;
    assert!(stdout.contains("--before cur1 for more"), "{stdout}");
    let (_, stderr) = nestr(&server, "json", &args).await;
    assert_eq!(
        notice(&stderr).unwrap(),
        json!({"nextCursor":"cur1","next":"--before cur1"})
    );
    assert_eq!(read_all(&server, &args).await, ["new", "old"]);
}

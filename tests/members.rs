use nestr_cli::api_client::NestrClient;
use nestr_cli::commands::members::{self, MembersQuery};
use serde_json::json;
use wiremock::matchers::{method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn user(id: &str, name: &str) -> serde_json::Value {
    json!({"_id": id, "username": format!("{id}@example.test"), "profile": {"fullName": name}})
}

#[tokio::test]
async fn members_page_reads_users_total_and_after_cursor() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/nests/c1/members"))
        .and(query_param("includeSubCircles", "true"))
        .and(query_param("includeSuspended", "true"))
        .and(query_param("limit", "2"))
        .and(query_param_is_missing("after"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "meta": {"source": "circle", "total": 3, "limit": 2, "count": 2, "has_more": true,
                     "includeSubCircles": true},
            "links": {"next": "https://app.example.test/api/nests/c1/members?limit=2&after=u2"},
            "data": [user("u1", "Ada Example"), user("u2", "Bo Example")]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let q = MembersQuery {
        include_sub_circles: true,
        include_suspended: true,
        limit: Some(2),
    };
    let page = members::fetch_page(&client, "c1", &q, None).await.unwrap();
    assert_eq!(page.users.len(), 2);
    assert_eq!(page.users[0]["profile"]["fullName"], "Ada Example");
    assert_eq!(page.next.as_deref(), Some("u2"));
    let meta = page.meta.unwrap();
    assert_eq!(meta["total"], 3);
    assert_eq!(meta["source"], "circle");
}

#[tokio::test]
async fn members_page_sends_no_flags_it_was_not_given() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/nests/r1/members"))
        .and(query_param_is_missing("includeSubCircles"))
        .and(query_param_is_missing("includeSuspended"))
        .and(query_param_is_missing("limit"))
        .and(query_param("after", "u9"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "meta": {"source": "users", "total": 1, "limit": 200, "count": 1, "has_more": false},
            "data": [user("u1", "Ada Example")]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let page = members::fetch_page(&client, "r1", &MembersQuery::default(), Some("u9"))
        .await
        .unwrap();
    assert_eq!(page.users.len(), 1);
    assert_eq!(page.next, None);
}

#[tokio::test]
async fn members_all_follows_the_cursor_to_the_last_page() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/nests/c1/members"))
        .and(query_param("limit", "500"))
        .and(query_param_is_missing("after"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "meta": {"source": "circle", "total": 3, "limit": 500, "count": 2, "has_more": true},
            "links": {"next": "https://app.example.test/api/nests/c1/members?limit=500&after=u2"},
            "data": [user("u1", "Ada Example"), user("u2", "Bo Example")]
        })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/nests/c1/members"))
        .and(query_param("after", "u2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "meta": {"source": "circle", "total": 3, "limit": 500, "count": 1, "has_more": false},
            "data": [user("u3", "Cy Example")]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let q = MembersQuery {
        limit: Some(500),
        ..Default::default()
    };
    let all = members::fetch_all(&client, "c1", &q, 10).await.unwrap();
    let ids: Vec<&str> = all
        .users
        .iter()
        .map(|u| u["_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["u1", "u2", "u3"]);
    assert_eq!(all.meta.unwrap()["total"], 3);
    assert!(!all.capped);
}

#[tokio::test]
async fn members_all_stops_when_the_cursor_does_not_move() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/nests/c1/members"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "meta": {"source": "circle", "total": 9, "limit": 1, "count": 1, "has_more": true},
            "links": {"next": "https://app.example.test/api/nests/c1/members?after=u1"},
            "data": [user("u1", "Ada Example")]
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let all = members::fetch_all(&client, "c1", &MembersQuery::default(), 10)
        .await
        .unwrap();
    // First page has no cursor, second sends after=u1 and gets after=u1 back: stop there.
    assert_eq!(all.users.len(), 2);
    assert!(!all.capped);
}

#[test]
fn members_text_shows_names_total_and_the_next_cursor() {
    let users = vec![user("u1", "Ada Example"), user("u2", "Bo Example")];
    let meta = json!({"source": "circle", "total": 3, "count": 2, "has_more": true,
                      "includeSubCircles": false});
    let text = members::members_text(&users, Some(&meta), Some("u2"), None);
    assert!(text.contains("Ada Example"), "{text}");
    assert!(text.contains("Bo Example"), "{text}");
    assert!(text.contains("2 of 3 circle members"), "{text}");
    assert!(text.contains("--after u2"), "{text}");
}

#[test]
fn members_text_marks_suspended_members_and_names_assignees() {
    let mut suspended = user("u1", "Ada Example");
    suspended["workspaces"] = json!({"ws1": ["suspended"]});
    let meta = json!({"source": "users", "total": 1, "count": 1, "has_more": false});
    let text = members::members_text(&[suspended], Some(&meta), None, None);
    assert!(text.contains("suspended"), "{text}");
    assert!(text.contains("1 assignee"), "{text}");
    assert!(!text.contains("--after"), "{text}");
}

#[test]
fn members_text_says_when_there_are_none() {
    let meta = json!({"source": "circle", "total": 0, "count": 0, "has_more": false});
    let text = members::members_text(&[], Some(&meta), None, None);
    assert!(text.contains("no members"), "{text}");
}

#[test]
fn members_text_reads_suspension_for_the_active_workspace_only() {
    let mut u = user("u1", "Ada Example");
    u["workspaces"] = json!({"ws1": ["member"], "ws2": ["suspended"]});
    let meta = json!({"source": "circle", "total": 1, "count": 1, "has_more": false});
    let text = members::members_text(&[u.clone()], Some(&meta), None, Some("ws1"));
    assert!(!text.contains("suspended"), "{text}");
    let text = members::members_text(&[u], Some(&meta), None, Some("ws2"));
    assert!(text.contains("suspended"), "{text}");
}

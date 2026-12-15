use nestr_cli::api_client::NestrClient;
use nestr_cli::commands::templates::{self, CaptureOpts, TemplateOutcome};
use serde_json::json;
use wiremock::matchers::{body_json, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};

// ── templates list ──

#[tokio::test]
async fn list_reads_the_templates_offered_at_a_nest() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/nests/c1/templates"))
        .and(query_param_is_missing("label"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success", "meta": {"total": 2},
            "data": [
                {"_id": "facilitator", "title": "Facilitator", "kind": "role",
                 "labels": ["circleplus-role"], "source": "core", "scopeId": null,
                 "scopeTitle": null, "nodeCount": null, "followTemplate": true},
                {"_id": "t1", "title": "Sales circle", "kind": "circle",
                 "labels": ["circleplus-circle"], "source": "template", "scopeId": "ws1",
                 "scopeTitle": "Example Org", "nodeCount": 14, "followTemplate": false}
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let list = templates::fetch_list(&client, "c1", &[]).await.unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[1]["_id"], "t1");
}

#[tokio::test]
async fn list_joins_labels_into_one_comma_separated_param() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/nests/c1/templates"))
        .and(query_param("label", "circleplus-role,circleplus-circle"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success", "meta": {"total": 0}, "data": []
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let labels = vec!["circleplus-role".into(), "circleplus-circle".into()];
    let list = templates::fetch_list(&client, "c1", &labels).await.unwrap();
    assert!(list.is_empty());
}

#[test]
fn list_text_shows_title_kind_source_scope_and_size() {
    let data = vec![
        json!({"_id": "facilitator", "title": "Facilitator", "kind": "role",
               "source": "core", "scopeTitle": null, "nodeCount": null, "followTemplate": true}),
        json!({"_id": "t1", "title": "Sales circle", "kind": "circle", "source": "template",
               "scopeTitle": "Example Org", "nodeCount": 14, "followTemplate": false}),
    ];
    let text = templates::list_text(&data);
    for want in [
        "Facilitator",
        "facilitator",
        "core",
        "Sales circle",
        "Example Org",
        "14",
    ] {
        assert!(text.contains(want), "missing {want}: {text}");
    }
    assert!(text.contains("2 templates"), "{text}");
}

#[test]
fn list_text_says_when_nothing_is_offered() {
    assert!(templates::list_text(&[]).contains("No templates"));
}

// ── create from a template (nests create --template) ──

#[test]
fn apply_keys_are_added_only_when_given() {
    let mut body = json!({"parentId": "c1"});
    templates::apply_template_keys(&mut body, "t1", false, false);
    assert_eq!(body, json!({"parentId": "c1", "template": "t1"}));

    let mut body = json!({"parentId": "c1", "title": "Ops"});
    templates::apply_template_keys(&mut body, "facilitator", true, true);
    assert_eq!(
        body,
        json!({"parentId": "c1", "title": "Ops", "template": "facilitator",
               "followTemplate": true, "dryRun": true})
    );
}

#[tokio::test]
async fn create_from_template_returns_the_nest_and_its_report() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/nests"))
        .and(body_json(json!({"parentId": "c1", "template": "t1"})))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "data": {"_id": "n1", "title": "Sales circle",
                     "templateReport": {"intent": "apply", "created": 14, "skipped": [],
                                        "connectors": [{"title": "CRM", "tool": "kept",
                                                        "accessCreated": false}]}}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let body = json!({"parentId": "c1", "template": "t1"});
    let out = templates::create(&client, &body, false).await.unwrap();
    let TemplateOutcome::Created(data) = out else {
        panic!("expected Created, got {out:?}")
    };
    assert_eq!(data["_id"], "n1");
    assert_eq!(data["templateReport"]["created"], 14);
}

#[tokio::test]
async fn create_from_template_dry_run_returns_the_report_only() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/nests"))
        .and(body_json(
            json!({"parentId": "c1", "template": "t1", "dryRun": true}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "data": {"dryRun": true,
                     "templateReport": {"intent": "apply", "created": 14, "skipped": [],
                                        "connectors": [], "dryRun": true}}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let body = json!({"parentId": "c1", "template": "t1", "dryRun": true});
    let out = templates::create(&client, &body, true).await.unwrap();
    assert!(matches!(out, TemplateOutcome::DryRun(_)), "{out:?}");
}

#[tokio::test]
async fn a_large_template_answers_202_and_runs_in_the_background() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/nests"))
        .respond_with(ResponseTemplate::new(202).set_body_json(json!({
            "status": "accepted",
            "data": {"_id": "n1", "title": "Big org",
                     "data": {"templateRun": {"status": "running", "created": 1, "total": 900}}}
        })))
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let body = json!({"parentId": "c1", "template": "t1"});
    let out = templates::create(&client, &body, false).await.unwrap();
    let TemplateOutcome::Running(data) = out else {
        panic!("expected Running, got {out:?}")
    };
    assert_eq!(data["_id"], "n1");
}

#[test]
fn a_dry_run_that_created_a_nest_is_an_error() {
    // An older server ignores dryRun and template and makes a plain nest.
    let raw = json!({"status": "success", "data": {"_id": "n1", "title": "Ops"}});
    let err = templates::classify(raw, true).unwrap_err().to_string();
    assert!(err.contains("dry run"), "{err}");
    assert!(err.contains("n1"), "{err}");
}

#[test]
fn a_create_without_a_report_says_the_server_ignored_the_template() {
    let raw = json!({"status": "success", "data": {"_id": "n1", "title": "Ops"}});
    let err = templates::classify(raw, false).unwrap_err().to_string();
    assert!(err.contains("newer Nestr server"), "{err}");
    assert!(err.contains("n1"), "{err}");
}

#[test]
fn outcome_text_covers_each_shape() {
    let created = TemplateOutcome::Created(json!({
        "_id": "n1", "title": "Sales circle",
        "templateReport": {"intent": "apply", "created": 14,
                           "skipped": [{"count": 2, "reason": "unreadable-or-excluded"}],
                           "connectors": [{"title": "CRM", "tool": "cleared"}]}
    }));
    let text = templates::outcome_text(&created);
    assert!(text.contains("14 items"), "{text}");
    assert!(
        text.contains("skipped 2 (unreadable-or-excluded)"),
        "{text}"
    );
    assert!(text.contains("CRM: tool cleared"), "{text}");

    let dry = TemplateOutcome::DryRun(json!({
        "dryRun": true,
        "templateReport": {"intent": "capture", "created": 5, "skipped": [], "connectors": []}
    }));
    let text = templates::outcome_text(&dry);
    assert!(text.contains("Dry run"), "{text}");
    assert!(text.contains("would create 5 items"), "{text}");
    assert!(text.contains("Nothing was written"), "{text}");

    let running = TemplateOutcome::Running(json!({
        "_id": "n1", "title": "Big org",
        "data": {"templateRun": {"status": "running", "created": 1, "total": 900}}
    }));
    let text = templates::outcome_text(&running);
    assert!(text.contains("900"), "{text}");
    assert!(text.contains("nestr nests get n1"), "{text}");
}

// ── templates capture ──

#[test]
fn capture_body_sends_only_the_flags_given() {
    let body = templates::capture_body("item1", "ws1", &CaptureOpts::default());
    assert_eq!(
        body,
        json!({"parentId": "ws1", "type": "template", "source": "item1"})
    );

    let opts = CaptureOpts {
        title: Some("Sales circle".into()),
        governance_only: true,
        include_users: true,
        include_comments: true,
        dry_run: true,
    };
    let body = templates::capture_body("item1", "ws1", &opts);
    assert_eq!(
        body,
        json!({"parentId": "ws1", "type": "template", "source": "item1",
               "title": "Sales circle", "governanceOnly": true, "includeUsers": true,
               "includeComments": true, "dryRun": true})
    );
}

#[tokio::test]
async fn capture_returns_the_new_template_and_its_report() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/nests"))
        .and(body_json(
            json!({"parentId": "ws1", "type": "template", "source": "item1"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": "success",
            "data": {"_id": "t9", "title": "Sales circle", "type": "template",
                     "template": {"rootId": "t9", "kind": "circle", "scopeId": "ws1"},
                     "templateReport": {"intent": "capture", "created": 12, "skipped": [],
                                        "connectors": []}}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let client = NestrClient::new(server.uri(), "tok").unwrap();
    let body = templates::capture_body("item1", "ws1", &CaptureOpts::default());
    let out = templates::create(&client, &body, false).await.unwrap();
    let TemplateOutcome::Created(data) = &out else {
        panic!("expected Created, got {out:?}")
    };
    assert_eq!(data["_id"], "t9");
    let text = templates::outcome_text(&out);
    assert!(text.contains("Captured template"), "{text}");
    assert!(text.contains("12 items"), "{text}");
}

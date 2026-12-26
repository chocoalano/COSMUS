//! Agen dan peran lewat aplikasi: hak anggota, instruksi yang sampai ke model, dan keadaan yang dibaca layar.

mod alat;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use alat::{Desk, code};
use cosmus_ai_gateway::{Counted, InferenceGateway, Model, Reply, Request, Simulator};
use cosmus_app_core::{AgentDraft, HandOver, Office, RoleDraft, TaskDraft, Terms, new_id};
use cosmus_domain::work::{TaskStatus, Template};

const ROLE: RoleDraft<'_> = RoleDraft {
    name: "Penulis rilis",
    description: "Menulis catatan rilis.",
    instructions: "Tulis tepat tiga kalimat.",
};

/// Simulator yang mengingat permintaannya.
struct Listener(Simulator, Mutex<Vec<Request>>);

impl InferenceGateway for Listener {
    fn models(&self) -> Vec<Model> {
        self.0.models()
    }
    fn count_tokens<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Counted<'a> {
        self.0.count_tokens(model_ref, request)
    }
    fn generate<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Reply<'a> {
        self.1.lock().unwrap().push(request.clone());
        self.0.generate(model_ref, request)
    }
}

fn listener() -> Arc<Listener> {
    Arc::new(Listener(Simulator::new(Duration::ZERO), Mutex::default()))
}

fn office(desk: &Desk) -> Office {
    desk.device.app.opened().unwrap().unwrap().office
}

#[tokio::test]
async fn the_instructions_of_a_new_role_reach_the_model() {
    let heard = listener();
    let mut desk = Desk::with(heard.clone()).await;
    let role = desk.device.app.create_role(&ROLE, &new_id()).unwrap();
    let draft = AgentDraft { name: "Wulan", role_key: &role, sprite: "mira" };
    let agent = desk.device.app.create_agent(&draft, &new_id()).unwrap();
    desk.restart();
    let project = desk.project();
    let task = TaskDraft {
        title: "Catatan",
        instructions: "Rangkum rilis ini.",
        agent_id: Some(&agent),
        template: Template::Brief,
        waits_for: &[],
        terms: Terms::default(),
    };
    let task = desk.device.app.create_task(&project, &task, &new_id()).unwrap();
    desk.start(&task, &[]).unwrap();
    desk.until(|_| desk.status(&task) == TaskStatus::Review).await;

    let sent = heard.1.lock().unwrap()[0].clone();
    assert!(sent.system.starts_with("Anda Wulan, anggota tim COSMUS."), "{}", sent.system);
    assert!(sent.system.ends_with("Peran Anda: Penulis rilis. Tulis tepat tiga kalimat."), "{}", sent.system);
    assert!(!sent.prompt.contains("tiga kalimat"));
}

#[tokio::test]
async fn only_owners_and_admins_manage_the_crew() {
    let desk = Desk::with(listener()).await;
    let app = &desk.device.app;
    let agent = AgentDraft { name: "Wulan", role_key: "qa", sprite: "mira" };
    for role in ["operator", "reviewer", "viewer"] {
        desk.become_role(role);
        assert_eq!(code(app.create_role(&ROLE, &new_id())), "FORBIDDEN", "{role}");
        assert_eq!(code(app.create_agent(&agent, &new_id())), "FORBIDDEN", "{role}");
    }
    desk.become_role("admin");
    assert_eq!((office(&desk).agents.len(), office(&desk).roles.len()), (10, 9));
    let id = app.create_agent(&agent, &new_id()).unwrap();
    let made = office(&desk).agents.into_iter().find(|agent| agent.id == id).unwrap();
    assert_eq!((made.name.as_str(), made.role_name.as_str()), ("Wulan", "QA"));
    app.set_agent_active(&id, made.version, false).unwrap();
    app.dismiss_agent(&id, made.version + 1, HandOver::Unassigned).unwrap();
    assert_eq!(office(&desk).agents.len(), 10);
}

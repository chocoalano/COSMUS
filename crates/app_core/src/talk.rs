//! Satu pertanyaan ke model di tengah pekerjaan yang terdiri dari banyak putaran. Isinya dicatat sebelum dikirim, dan
//! pemakaiannya sesudah dijawab.

use std::time::Duration;

use cosmus_ai_gateway::{
    InferenceGateway, Request,
    cloud::{self, CloudError, Connection},
};
use cosmus_approval::EgressScope;
use cosmus_storage_sqlite::{CallEnd, Job, Limits, Usage};
use tokio::{select, sync::Notify, time::sleep};

use crate::{
    AppService,
    cloud::{connection_of, host_of},
    models::LocalModels,
    worker::{Round, Settling, recorded},
};

pub(crate) const UNSAVED: &str = "STORAGE_UNAVAILABLE";

/// Mengapa modelnya tidak menjawab.
pub(crate) enum Halt {
    Cancelled,
    Broke(&'static str),
    /// Waktu pekerjaannya habis.
    Late,
    Limited(Option<i64>),
    /// Pemakaian modelnya belum bisa ditulis.
    Unsettled(Settling),
}

pub(crate) struct Talk<'a> {
    pub(crate) app: &'a AppService,
    pub(crate) workspace_id: &'a str,
    pub(crate) job: &'a Job,
    pub(crate) stop: &'a Notify,
    /// Alamat model cloud yang disetujui orangnya.
    pub(crate) host: Option<&'a str>,
}

type Said = (Result<String, Halt>, Settling);

impl Talk<'_> {
    /// `requests` dari yang terpanjang. Yang pertama muat yang dikirim, paling lama selama `patience`.
    pub(crate) async fn ask(&self, requests: Vec<Request>, patience: Duration) -> Result<String, Halt> {
        let limits = self.job.limits.ok_or(Halt::Broke("INVALID_STATE"))?;
        let (answer, settling) = match connection_of(self.job) {
            Some(connection) => self.away(&connection, limits, requests, patience).await?,
            None => self.here(limits, requests, patience).await?,
        };
        let settled = self.app.within(self.workspace_id, |open, now_ms| {
            let (usage, id) = (settling.usage.as_ref(), settling.response_id.as_deref());
            open.workspace.settle_cloud_call(&settling.call, settling.end, usage, id, now_ms)
        });
        if settled.is_err() {
            return Err(Halt::Unsettled(settling));
        }
        answer
    }

    async fn here(&self, limits: Limits, requests: Vec<Request>, patience: Duration) -> Result<Said, Halt> {
        let model_ref = self.job.model_ref.as_ref().ok_or(Halt::Broke("INVALID_STATE"))?;
        let gateway: &dyn InferenceGateway =
            if LocalModels::owns(model_ref) { &self.app.local } else { &*self.app.gateway };
        let known = gateway.models().into_iter().find(|model| model.model_ref == *model_ref);
        let model = known.ok_or(Halt::Broke("RUNTIME_UNAVAILABLE"))?;
        let mut fitting = None;
        for request in requests {
            let counted = select! {
                biased;
                () = self.stop.notified() => return Err(Halt::Cancelled),
                counted = gateway.count_tokens(model_ref, &request) => counted,
            };
            if counted.map_err(|error| Halt::Broke(error.code()))? <= limits.input_tokens {
                fitting = Some(request);
                break;
            }
        }
        let request = fitting.ok_or(Halt::Broke("INPUT_TOO_LONG"))?;
        let sent = self.app.within(self.workspace_id, |open, now_ms| {
            open.workspace.send_mission_round(&self.job.run_id, &model.scope, &shown(&request), now_ms)
        });
        let call = sent.map_err(|_| Halt::Broke(UNSAVED))?;
        let (answer, end, usage) = select! {
            biased;
            () = self.stop.notified() => (Err(Halt::Cancelled), CallEnd::Cancelled, None),
            () = sleep(patience) => (Err(Halt::Late), CallEnd::Failed, None),
            answer = gateway.generate(model_ref, &request) => {
                let end = if answer.text.is_ok() { CallEnd::Completed } else { CallEnd::Failed };
                (answer.text.map_err(|error| Halt::Broke(error.code())), end, answer.usage)
            }
        };
        Ok((answer, settling(call, end, usage.map(recorded), None)))
    }

    async fn away(
        &self,
        connection: &Connection,
        limits: Limits,
        requests: Vec<Request>,
        patience: Duration,
    ) -> Result<Said, Halt> {
        // Alamatnya bagian dari yang disetujui.
        let host = host_of(connection).map_err(|error| Halt::Broke(error.code()))?;
        if self.host != Some(host.as_str()) {
            return Err(Halt::Broke("EGRESS_CHANGED"));
        }
        let secret_ref = self.job.secret_ref.as_ref().ok_or(Halt::Broke("INVALID_STATE"))?;
        let mut requests = requests.into_iter();
        let request = requests.find(|request| cloud::input_ceiling(request) <= limits.input_tokens);
        let request = request.ok_or(Halt::Broke("INPUT_TOO_LONG"))?;
        let input_ceiling = cloud::input_ceiling(&request);
        let parcel = cloud::parcel(connection, &request);
        let parcel = parcel.map_err(|error| Halt::Broke(CloudError::from(error).code()))?;
        let key = self.app.provider_key(secret_ref).map_err(|error| Halt::Broke(error.code()))?;
        let scope = EgressScope { run_id: self.job.run_id.clone(), digest: parcel.digest() };
        let text = shown(&request);
        let permitted = self.app.permit(self.workspace_id, scope, input_ceiling, Some(Round::Mission(&text)));
        let (permit, call) = permitted.map_err(Halt::Broke)?;
        self.app.keep_anchors().await;
        let (answer, end, usage, response_id) = select! {
            biased;
            () = self.stop.notified() => (Err(Halt::Cancelled), CallEnd::Cancelled, None, None),
            () = sleep(patience) => (Err(Halt::Late), CallEnd::Failed, None, None),
            report = cloud::ask(&self.app.providers, permit, connection, &parcel, &key) => {
                let end = if report.result.is_ok() { CallEnd::Completed } else { CallEnd::Failed };
                let answer = report.result.map_err(|error| match error {
                    CloudError::RateLimited { wait_s } => {
                        let wait_ms = wait_s.and_then(|wait| i64::try_from(wait).ok()).map(|wait| wait * 1_000);
                        Halt::Limited(wait_ms.map(|wait| self.app.now_ms() + wait))
                    }
                    error => Halt::Broke(error.code()),
                });
                (answer, end, report.usage.map(recorded), report.response_id)
            }
        };
        Ok((answer, settling(call, end, usage, response_id)))
    }
}

/// Seluruh isi permintaan, seperti yang disimpan untuk dilihat orangnya.
fn shown(Request { system, prompt, .. }: &Request) -> String {
    format!("{system}\n\n{prompt}")
}

const fn settling(call: String, end: CallEnd, usage: Option<Usage>, response_id: Option<String>) -> Settling {
    Settling { call, end, usage, response_id }
}

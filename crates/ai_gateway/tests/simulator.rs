//! Simulator berlabel dan build tanpa model. AC-06 memakai angka 420 dan 210.

use std::time::Duration;

use cosmus_ai_gateway::{GatewayError, InferenceGateway, NoModel, Request, Simulator, TokenUsage};
use cosmus_domain::work::Template;

fn request(template: Template, prompt: &str) -> Request {
    Request {
        template,
        system: "Anda Raka.".into(),
        prompt: prompt.into(),
        max_output_tokens: 600,
        shape: None,
    }
}

#[tokio::test]
async fn the_simulator_says_what_it_is_and_reports_fixed_usage() {
    let simulator = Simulator::new(Duration::ZERO);
    let [model] = &simulator.models()[..] else { panic!("simulator punya satu model") };
    assert_eq!(model.scope, "simulation");
    for (template, input, output) in
        [(Template::Brief, 420, 210), (Template::Script, 680, 290), (Template::General, 300, 150)]
    {
        let request = request(template, "Harga Rp18.000");
        assert_eq!(simulator.count_tokens(&model.model_ref, &request).await, Ok(input));
        let answer = simulator.generate(&model.model_ref, &request).await;
        assert_eq!(answer.usage, Some(TokenUsage::new(input, output)));
        let text = answer.text.unwrap();
        assert!(text.starts_with("Contoh dari simulator. Tidak ada model yang dipanggil."));
        assert!(text.contains("Harga Rp18.000"));
    }
}

#[tokio::test]
async fn long_input_counts_more_and_output_stays_within_its_limit() {
    let simulator = Simulator::new(Duration::ZERO);
    let long = request(Template::Brief, &"kata ".repeat(8_000));
    assert_eq!(simulator.count_tokens("", &long).await, Ok(10_003));
    let short = Request { max_output_tokens: 50, ..request(Template::Brief, "x") };
    assert_eq!(simulator.generate("", &short).await.usage.unwrap().output, 50);
}

#[tokio::test]
async fn without_a_model_nothing_is_answered() {
    let request = request(Template::Brief, "x");
    assert_eq!(NoModel.models(), []);
    assert_eq!(NoModel.count_tokens("", &request).await, Err(GatewayError::Unavailable));
    assert_eq!(NoModel.generate("", &request).await, GatewayError::Unavailable.into());
}

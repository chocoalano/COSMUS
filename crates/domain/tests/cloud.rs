//! Provider, region, dan ID model yang boleh dihubungkan. AC-07, AC-12.

use cosmus_domain::{
    address::{AddressError, BaseUrl},
    work::{Provider, Region, is_model_id},
};

#[test]
fn a_region_or_an_address_is_required_only_where_the_provider_has_one() {
    let base = BaseUrl::parse("https://ai.contoh.com/v1").unwrap();
    for provider in Provider::ALL {
        let (is_qwen, is_open) = (*provider == Provider::QwenCloud, *provider == Provider::Compatible);
        assert_eq!(provider.accepts(None, None), !is_qwen && !is_open, "{provider:?}");
        assert_eq!(provider.accepts(None, Some(&base)), is_open, "{provider:?}");
        for region in Region::ALL {
            assert_eq!(provider.accepts(Some(*region), None), is_qwen, "{provider:?} {region:?}");
            assert!(!provider.accepts(Some(*region), Some(&base)), "{provider:?} {region:?}");
        }
    }
}

/// `OPENAI_API_BASE`. Bentuk yang tersimpan sama dengan yang tampil dan yang dihubungi.
#[test]
fn a_base_address_has_one_spelling() {
    for (typed, stored, host, path) in [
        ("https://openrouter.ai/api/v1", "https://openrouter.ai/api/v1", "openrouter.ai", "/api/v1"),
        (" https://AI.Contoh.com/v1/ ", "https://ai.contoh.com/v1", "ai.contoh.com", "/v1"),
        ("HTTPS://ai.contoh.com", "https://ai.contoh.com", "ai.contoh.com", ""),
        ("https://ai.contoh.com:443/V1", "https://ai.contoh.com/V1", "ai.contoh.com", "/V1"),
        ("https://ai.contoh.com:8443/v1", "https://ai.contoh.com:8443/v1", "ai.contoh.com:8443", "/v1"),
        (
            "https://xn--conth-7ta.com/a~b_c-1.2",
            "https://xn--conth-7ta.com/a~b_c-1.2",
            "xn--conth-7ta.com",
            "/a~b_c-1.2",
        ),
    ] {
        let base = BaseUrl::parse(typed).unwrap();
        assert_eq!((base.to_string().as_str(), base.host(), base.path()), (stored, host, path));
        assert_eq!(BaseUrl::parse(stored).as_ref(), Ok(&base));
    }
}

/// T78, T79: tidak ada bentuk yang menyamarkan host, menuju jaringan lokal, atau membawa kunci di alamatnya.
#[test]
fn a_base_address_is_a_public_name_over_https() {
    use AddressError::{Known, Malformed, NotHttps, NotPublic};
    let long = format!("https://ai.contoh.com/{}", "a".repeat(200));
    let label = format!("https://{}.com/v1", "a".repeat(64));
    for (typed, expected) in [
        ("", NotHttps),
        ("ai.contoh.com/v1", NotHttps),
        ("http://ai.contoh.com/v1", NotHttps),
        ("file:///etc/passwd", NotHttps),
        ("https:/ai.contoh.com", NotHttps),
        ("https://localhost/v1", NotPublic),
        ("https://localhost:11434/v1", NotPublic),
        ("https://model.localhost/v1", NotPublic),
        ("https://nas.local/v1", NotPublic),
        ("https://llm.internal/v1", NotPublic),
        ("https://127.0.0.1/v1", NotPublic),
        ("https://192.168.1.5:8080/v1", NotPublic),
        ("https://0x7f.1/v1", NotPublic),
        ("https://contoh.0x7f/v1", NotPublic),
        ("https://2130706433/v1", NotPublic),
        ("https://[::1]/v1", Malformed),
        ("https:///v1", Malformed),
        ("https://ai.contoh.com./v1", Malformed),
        ("https://ai..contoh.com/v1", Malformed),
        ("https://-ai.contoh.com/v1", Malformed),
        ("https://api.openai.com@jahat.com/v1", Malformed),
        ("https://kunci:rahasia@ai.contoh.com/v1", Malformed),
        ("https://ai.contoh.com/v1?key=rahasia", Malformed),
        ("https://ai.contoh.com/v1#a", Malformed),
        ("https://ai.contoh.com/a/../b", Malformed),
        ("https://ai.contoh.com/./b", Malformed),
        ("https://ai.contoh.com//b", Malformed),
        ("https://ai.contoh.com/a%2fb", Malformed),
        ("https://ai.contoh.com\\@jahat.com", Malformed),
        ("https://ai.contoh.com/a b", Malformed),
        ("https://ai.contoh.com/a\nb", Malformed),
        ("https://аi.contoh.com/v1", Malformed),
        ("https://ai.contoh.com/v\u{200b}1", Malformed),
        ("https://ai.contoh.com:/v1", Malformed),
        ("https://ai.contoh.com:0/v1", Malformed),
        ("https://ai.contoh.com:0443/v1", Malformed),
        ("https://ai.contoh.com:65536/v1", Malformed),
        ("https://ai.contoh.com:+80/v1", Malformed),
        (&long, Malformed),
        (&label, Malformed),
        ("https://api.openai.com/v1", Known(Provider::OpenAi)),
        ("https://API.openai.com:8443/v1", Known(Provider::OpenAi)),
        ("https://api.anthropic.com/v1", Known(Provider::Anthropic)),
        ("https://generativelanguage.googleapis.com/v1beta/openai", Known(Provider::Gemini)),
        ("https://api.deepseek.com", Known(Provider::DeepSeek)),
        ("https://ap-southeast-1.maas.qwencloudapi.com/compatible-mode/v1", Known(Provider::QwenCloud)),
    ] {
        assert_eq!(BaseUrl::parse(typed), Err(expected), "{typed:?}");
    }
}

/// Banyak layanan memberi nama pemilik di depan nama model. Nama itu hanya masuk ke isi permintaan.
#[test]
fn only_a_compatible_service_takes_a_model_id_with_an_owner() {
    for id in ["meta-llama/Llama-3.3-70B-Instruct", "@cf/meta/llama-3.1-8b", "qwen/qwen4:free"] {
        for provider in Provider::ALL {
            assert_eq!(provider.names(id), *provider == Provider::Compatible, "{provider:?} {id}");
        }
    }
    for provider in Provider::ALL {
        assert!(provider.names("gpt-6.3-astra"));
        for bad in ["", "/a", "a//b", "a/../b", "a/", "a b", "a?b", "a\\b", "módel", &"a".repeat(129)] {
            assert!(!provider.names(bad), "{provider:?} {bad:?}");
        }
    }
}

#[test]
fn a_model_id_cannot_change_the_address_it_is_put_in() {
    for good in
        ["claude-opus-5-6", "gpt-6.3-astra", "ft:gpt-6-luna:org::a1", "qwen4-max", "a", &"a".repeat(128)]
    {
        assert!(is_model_id(good), "{good}");
    }
    let long = "a".repeat(129);
    for bad in [
        "",
        " ",
        "..",
        ".a",
        "a/b",
        "../v1/files",
        "a?key=1",
        "a#b",
        "a%2fb",
        "a b",
        "a\nb",
        "a\\b",
        "módel",
        ":a",
        &long,
    ] {
        assert!(!is_model_id(bad), "{bad:?}");
    }
}

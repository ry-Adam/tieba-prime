//! 签名使用排序后的原始 UTF-8 字段，最后才对整个表单做 URL 编码。
use md5::{Digest, Md5};

pub type Form = Vec<(String, String)>;

fn signed(mut fields: Form, salt: &[u8]) -> Form {
    fields.retain(|(k, _)| k != "sign");
    let mut sorted: Vec<_> = fields.iter().collect();
    sorted.sort_unstable();
    let mut hash = Md5::new();
    for (key, value) in sorted {
        hash.update(key);
        hash.update(b"=");
        hash.update(value);
    }
    hash.update(salt);
    fields.push(("sign".into(), hex::encode(hash.finalize())));
    fields
}

pub fn sign_app(fields: Form) -> Form {
    signed(fields, b"tiebaclient!!!")
}

/// 与 aiotieba 4.9.0 的 pack_web_sign_form_request 一致。
pub fn sign_web(mut fields: Form) -> Form {
    fields.retain(|(k, _)| k != "_client_type");
    fields.push(("_client_type".into(), "20".into()));
    signed(fields, b"36770b1f34c9bbf2e7d1a99d2b82fa9e")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn golden_app() {
        let form = sign_app(vec![
            ("b".into(), "1".into()),
            ("a".into(), "中文&?".into()),
        ]);
        assert_eq!(form[2].1, "d3294b5bb75124088f2b9b0aff6fe354");
        assert_eq!(sign_app(form.clone()), form);
        assert_eq!(sign_app(vec![])[0].1, "8bafcaa5e0b396536d4d7878549705e5");
    }
    #[test]
    fn golden_web() {
        let fields = [
            ("day", "1"),
            ("fid", "1001"),
            ("is_loop_ban", "0"),
            ("ntn", "banid"),
            ("portrait", "tb.1.test_alt"),
            ("reason", "吧规"),
            ("word", "-"),
            ("z", "6"),
        ];
        let form = sign_web(
            fields
                .into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        );
        assert_eq!(form[8], ("_client_type".into(), "20".into()));
        assert_eq!(form[9].1, "f46cfdce7641bd3d72745bc71c90c9a5");
        assert_eq!(sign_web(form.clone()), form);
    }
}

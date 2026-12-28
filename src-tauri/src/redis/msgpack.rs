use base64::{engine::general_purpose::STANDARD, Engine as _};
use serde::{
    de::{MapAccess, SeqAccess, Visitor},
    Deserialize, Deserializer,
};
use serde_json::{json, Value};
use std::collections::HashSet;

// JSON 没有二进制、扩展值或任意键映射。保留这些类型的原始内容，避免丢键和把非有限数显示为 null。
struct Packed(Value);
struct PackedVisitor;

impl<'de> Deserialize<'de> for Packed {
    fn deserialize<D: Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        decoder.deserialize_any(PackedVisitor)
    }
}

impl<'de> Visitor<'de> for PackedVisitor {
    type Value = Packed;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MessagePack value")
    }

    fn visit_unit<E>(self) -> Result<Packed, E> {
        Ok(Packed(Value::Null))
    }
    fn visit_bool<E>(self, v: bool) -> Result<Packed, E> {
        Ok(Packed(v.into()))
    }
    fn visit_i64<E>(self, v: i64) -> Result<Packed, E> {
        Ok(Packed(v.into()))
    }
    fn visit_u64<E>(self, v: u64) -> Result<Packed, E> {
        Ok(Packed(v.into()))
    }
    fn visit_f64<E>(self, v: f64) -> Result<Packed, E> {
        Ok(Packed(if v.is_finite() {
            v.into()
        } else {
            json!({"$float": v.to_string()})
        }))
    }
    fn visit_str<E>(self, v: &str) -> Result<Packed, E> {
        Ok(Packed(v.into()))
    }
    fn visit_bytes<E>(self, v: &[u8]) -> Result<Packed, E> {
        Ok(Packed(json!({"$binary": STANDARD.encode(v)})))
    }

    fn visit_newtype_struct<D: Deserializer<'de>>(self, decoder: D) -> Result<Packed, D::Error> {
        // rmp-serde 将扩展值交给 newtype visitor，内容为有符号类型编号和二进制载荷。
        let (tag, Packed(data)) = <(i8, Packed)>::deserialize(decoder)?;
        Ok(Packed(
            json!({"$ext": {"type":tag,"base64": data["$binary"]}}),
        ))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Packed, A::Error> {
        let mut values = Vec::new();
        while let Some(Packed(value)) = seq.next_element()? {
            values.push(value);
        }
        Ok(Packed(Value::Array(values)))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Packed, A::Error> {
        let mut pairs = Vec::new();
        while let Some((Packed(key), Packed(value))) = map.next_entry()? {
            pairs.push((key, value));
        }
        let mut names = HashSet::new();
        if pairs
            .iter()
            .all(|(key, _)| key.as_str().is_some_and(|name| names.insert(name)))
        {
            Ok(Packed(Value::Object(
                pairs
                    .into_iter()
                    .map(|(key, value)| (key.as_str().unwrap().to_owned(), value))
                    .collect(),
            )))
        } else {
            Ok(Packed(json!({"$map":pairs})))
        }
    }
}

pub(super) fn preview(data: &[u8]) -> Result<String, String> {
    use std::io::{self, Write};

    struct Preview(Vec<u8>);
    impl Write for Preview {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.0.len() + bytes.len() > 16 * 1024 * 1024 {
                return Err(io::Error::other("MessagePack preview exceeds 16 MiB"));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    let mut cursor = std::io::Cursor::new(data);
    let mut decoder = rmp_serde::Deserializer::new(&mut cursor);
    decoder.set_max_depth(32);
    let Packed(value) = Packed::deserialize(&mut decoder)
        .map_err(|_| "MessagePack 格式不匹配或包含暂不支持的类型")?;
    if cursor.position() != data.len() as u64 {
        return Err("MessagePack 数据包含多余字节".into());
    }
    let mut preview = Preview(Vec::new());
    serde_json::to_writer_pretty(&mut preview, &value)
        .map_err(|_| "MessagePack 格式化超出预览上限")?;
    String::from_utf8(preview.0).map_err(|_| "无法生成 MessagePack 预览".into())
}

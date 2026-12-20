//! Chave da API: lida de um arquivo na câmera e conferida no header `Authorization: Bearer <chave>`.

use std::fs;

/// Tamanho mínimo aceito para a chave (caracteres). Abaixo disso o camapi nem sobe.
const MIN_KEY_LEN: usize = 32;

pub struct ApiKey(Vec<u8>);

impl ApiKey {
    pub fn load(path: &str) -> Result<Self, String> {
        let raw = fs::read_to_string(path).map_err(|e| format!("nao leu a chave {path}: {e}"))?;
        Self::from_text(&raw).map_err(|e| format!("{e} ({path})"))
    }

    fn from_text(raw: &str) -> Result<Self, String> {
        let key = raw.trim();
        if key.len() < MIN_KEY_LEN {
            return Err(format!(
                "chave curta demais: minimo {MIN_KEY_LEN} caracteres"
            ));
        }
        Ok(Self(key.as_bytes().to_vec()))
    }

    /// `value` é o conteúdo do header Authorization, se veio.
    pub fn accepts(&self, value: Option<&str>) -> bool {
        let Some(token) = value.and_then(|v| v.trim().strip_prefix("Bearer ")) else {
            return false;
        };
        constant_time_eq(token.trim().as_bytes(), &self.0)
    }
}

/// Compara sem sair no primeiro byte diferente (o tempo não revela quanto da chave bateu).
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn aceita_so_a_chave_certa_com_bearer() {
        let key = ApiKey::from_text(&format!("{K}\n")).unwrap();
        assert!(key.accepts(Some(&format!("Bearer {K}"))));
        assert!(!key.accepts(Some(K)));
        assert!(!key.accepts(Some(&format!("Bearer {K}x"))));
        assert!(!key.accepts(Some("Bearer ")));
        assert!(!key.accepts(None));
    }

    #[test]
    fn recusa_chave_curta() {
        assert!(ApiKey::from_text("curta").is_err());
    }
}

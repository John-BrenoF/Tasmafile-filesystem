//! Percentual de progresso quantizado (0..=100): a barra de status so
//! redesenha quando o percentual inteiro muda, nunca a cada chunk.

/// Percentual inteiro de `done/total` (0..=100), usado para coalescer
/// eventos de progresso da operacao (download/copia) na UI.
pub fn percent_bucket(done: u64, total: u64) -> u32 {
    if total == 0 {
        return 0;
    }
    ((done.saturating_mul(100)) / total).min(100) as u32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_bucket_is_stable() {
        assert_eq!(percent_bucket(0, 100), 0);
        assert_eq!(percent_bucket(50, 100), 50);
        assert_eq!(percent_bucket(999, 1000), 99);
        assert_eq!(percent_bucket(1000, 1000), 100);
        assert_eq!(percent_bucket(5, 0), 0);
    }
}

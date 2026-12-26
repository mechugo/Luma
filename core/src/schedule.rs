//! Horários: qual cor vale agora. Só a conta, sem relógio nem lâmpada.

pub const DAY: u16 = 24 * 60;

/// Qual horário está valendo: `(posição na lista, dia em que ele começou)`.
///
/// `starts` são os minutos do dia (0..1440) em que cada cor começa, em qualquer
/// ordem. Cada uma vale até a próxima começar; antes da primeira do dia ainda
/// vale a última de ontem. Se duas começam juntas, vale a última da lista.
pub fn active(starts: &[u16], now: u16, day: i64) -> Option<(usize, i64)> {
    let latest = |limit: u16| {
        starts
            .iter()
            .enumerate()
            .filter(|(_, m)| **m < DAY && **m <= limit)
            .max_by_key(|(i, m)| (**m, *i))
            .map(|(i, _)| i)
    };
    latest(now)
        .map(|i| (i, day))
        .or_else(|| latest(DAY - 1).map(|i| (i, day - 1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const MANHA: u16 = 7 * 60;
    const NOITE: u16 = 19 * 60;

    #[test]
    fn vazio_nao_tem_cor() {
        assert_eq!(active(&[], 600, 10), None);
        assert_eq!(active(&[DAY], 600, 10), None); // horário inválido
    }

    #[test]
    fn troca_no_minuto_exato() {
        let s = [MANHA, NOITE];
        assert_eq!(active(&s, MANHA - 1, 10), Some((1, 9)));
        assert_eq!(active(&s, MANHA, 10), Some((0, 10)));
        assert_eq!(active(&s, NOITE - 1, 10), Some((0, 10)));
        assert_eq!(active(&s, NOITE, 10), Some((1, 10)));
    }

    #[test]
    fn madrugada_continua_com_a_noite_de_ontem() {
        // 23:59 e 00:00 são o MESMO período: não pode trocar de novo à meia-noite
        let s = [NOITE, MANHA]; // fora de ordem de propósito
        assert_eq!(active(&s, DAY - 1, 10), Some((0, 10)));
        assert_eq!(active(&s, 0, 11), Some((0, 10)));
    }

    #[test]
    fn um_horario_so_vale_o_dia_todo() {
        assert_eq!(active(&[NOITE], 0, 11), Some((0, 10)));
        assert_eq!(active(&[NOITE], NOITE, 11), Some((0, 11)));
    }

    #[test]
    fn empate_vale_o_ultimo() {
        assert_eq!(active(&[NOITE, NOITE], NOITE, 1), Some((1, 1)));
    }
}

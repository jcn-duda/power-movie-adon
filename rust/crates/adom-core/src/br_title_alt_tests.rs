use super::alt_title_variant;

#[test]
fn tira_o_segundo_nome_antes_do_ano() {
    assert_eq!(
        alt_title_variant(
            "A Hora do Lobisomem / Bala de Prata (1985) [DUBLADO]",
            false
        )
        .as_deref(),
        Some("A Hora do Lobisomem (1985) [DUBLADO]")
    );
    assert_eq!(
        alt_title_variant(
            "Um Guarda-Florestal / Na Mira (2023) [1080p BLU-RAY LEGENDADO]",
            false
        )
        .as_deref(),
        Some("Um Guarda-Florestal (2023) [1080p BLU-RAY LEGENDADO]")
    );
}

#[test]
fn sem_ano_no_titulo_nao_ha_variante() {
    // Apache publica sem o ano: com a barra o nome sozinho prova pouco.
    assert_eq!(
        alt_title_variant("A Hora do Lobisomem / Bala de Prata [DUBLADO]", false),
        None
    );
}

#[test]
fn serie_nao_tem_variante() {
    // Em série o trecho depois da barra carrega o episódio.
    assert_eq!(
        alt_title_variant("Titans 1ª Temporada (2018) / WEB-DL [720p LEGENDADO]", true),
        None
    );
}

#[test]
fn pack_com_nome_repetido_nao_vira_um_filme() {
    assert_eq!(
        alt_title_variant("Matrix / Matrix Reloaded (1999) [DUBLADO]", false),
        None
    );
    assert_eq!(
        alt_title_variant(
            "A Força de um Amor / A Força do Amor (1983) [1080p DUBLADO]",
            false
        ),
        None
    );
}

#[test]
fn segundo_nome_com_digito_ou_duas_barras_fica() {
    assert_eq!(
        alt_title_variant("Filme / Outro Filme 2 (1991) [DUBLADO]", false),
        None
    );
    assert_eq!(
        alt_title_variant("Um / Dois / Tres (1990) [DUBLADO]", false),
        None
    );
}

#[test]
fn lixo_tecnico_depois_da_barra_so_sai_do_titulo() {
    // A barra também separa lixo de formatação; tirá-lo não muda o nome nem o
    // ano, então a variante é inofensiva.
    assert_eq!(
        alt_title_variant("Alfa 2018 / BluRay | – [720p BLURAY DUBLADO]", false).as_deref(),
        Some("Alfa 2018 [720p BLURAY DUBLADO]")
    );
}

#[test]
fn sem_delimitador_depois_da_barra_nao_ha_variante() {
    assert_eq!(
        alt_title_variant("A Hora do Lobisomem / Bala de Prata 1985 DUBLADO", false),
        None
    );
}

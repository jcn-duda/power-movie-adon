use super::*;

#[test]
fn anime_de_cena_dual_via_mico_nao_vira_br_nem_promessa() {
    let audit = AudioAudit::default();
    let title =
        "JUJUTSU KAISEN S03E01 1080p CR WEB-DL DUAL AAC2.0 H 264 -VARYG (Dual-Audio, Multi-Subs)";
    let item = RawItem {
        title: Some(title.into()),
        indexer: Some("mico".into()),
        is_br: true,
        ..RawItem::default()
    };
    assert!(
        !origin_is_br(&item, title, &audit),
        "VARYG Dual-Audio+Multi-Subs republicado pelo Mico não é origem BR"
    );
    let p = audio_proof(&item, title, false, &audit);
    assert!(!p.dub_claim && !p.dubbed && p.chip_audio.is_empty());
    // Mesmo se chamado com is_br=true direto, não promete dublagem.
    assert!(!audio_proof(&item, title, true, &audit).dub_claim);

    // MULTi (Multi-Audio, Multi-Subs) da CR pode trazer pt-BR: fica como BR.
    let multi_title =
        "JUJUTSU KAISEN S03E01 1080p CR WEB-DL MULTi AAC2.0 H 264 -VARYG (Multi-Audio, Multi-Subs)";
    let multi_item = RawItem {
        title: Some(multi_title.into()),
        indexer: Some("mico".into()),
        is_br: true,
        ..RawItem::default()
    };
    assert!(origin_is_br(&multi_item, multi_title, &audit));
    assert!(audio_proof(&multi_item, multi_title, true, &audit).dub_claim);

    // BluDV DUAL com sinal de português continua BR e com promessa.
    let bludv_title = "Coração.Selvagem.2026.WEB-DL.1080p.x264.DUAL.5.1-STARCKFILMES";
    let bludv_item = RawItem {
        title: Some(bludv_title.into()),
        is_br: true,
        ..RawItem::default()
    };
    assert!(origin_is_br(&bludv_item, bludv_title, &audit));
    assert!(audio_proof(&bludv_item, bludv_title, true, &audit).dub_claim);
}

fn post_with_dn(title: &str, dn: &str) -> RawItem {
    RawItem {
        title: Some(title.into()),
        indexer: Some("nerdfilmes".into()),
        is_br: true,
        magnet: Some(format!("magnet:?xt=urn:btih:{}&dn={dn}", "b".repeat(40))),
        ..RawItem::default()
    }
}

#[test]
fn post_br_dublado_com_dn_de_cena_en_perde_a_origem_br() {
    // Caso real (2026-12-21, Bad Monkey S01E01): os três posts "DUBLADO" do
    // NerdFilmes eram magnets gringos do TorrentGalaxy; o 1080p tocou em inglês.
    let audit = AudioAudit::default();
    for (title, dn) in [
        (
            "Bad Monkey 1ª Temporada E01 [1080p DUBLADO]",
            "Bad Monkey S01E01 The Floating-Human-Body-Parts Capital of America 1080p ATVP WEB-DL DDP5 1 Atmos H 264-FLUX[TGx]",
        ),
        (
            "Bad Monkey 1ª Temporada E01 [720p DUBLADO 2.20 GB]",
            "Bad+Monkey+S01E01+The+Floating-Human-Body-Parts+Capital+of+America+720p+ATVP+WEB-DL+DDP5+1+H+264-NTb[TGx]",
        ),
        (
            "Bad Monkey 1ª Temporada E01 [2160p DUBLADO]",
            "Bad.Monkey.S01E01.2160p.WEB.h265-ETHEL[TGx]",
        ),
    ] {
        let item = post_with_dn(title, dn);
        assert!(!origin_is_br(&item, title, &audit), "{dn}");
        assert!(!audio_proof(&item, title, false, &audit).dub_claim, "{dn}");
    }

    // Do acervo (sem magnet próprio): o `dn` vem do banco e veta igual.
    let title = "Bad Monkey 1ª Temporada E01 [2160p DUBLADO]";
    let do_acervo = RawItem {
        title: Some(title.into()),
        bank_br_dub: true,
        bank_dn: Some("Bad.Monkey.S01E01.2160p.WEB.h265-ETHEL[TGx]".into()),
        ..RawItem::default()
    };
    assert!(!origin_is_br(&do_acervo, title, &audit));

    // Espelho do TPB (título EN truncado, sem promessa própria) que herdava o
    // BR pelo acervo: era o 1º da lista em produção.
    let tpb_title = "Bad Monkey S01E01 The Floating-Human-Body-Parts Capital of Ameri";
    let mut tpb = post_with_dn(
        tpb_title,
        "Bad+Monkey+S01E01+The+Floating-Human-Body-Parts+Capital+of+America+720p+ATVP+WEB-DL+DDP5+1+H+264-NTb[TGx]",
    );
    tpb.indexer = Some("thepiratebay".into());
    tpb.is_br = false;
    tpb.bank_br_dub = true;
    assert!(!origin_is_br(&tpb, tpb_title, &audit));
}

#[test]
fn dn_de_cena_en_nao_veta_o_que_tem_prova_de_pt() {
    let audit = AudioAudit::default();
    let title = "Bad Monkey 1ª Temporada E01 [1080p DUBLADO]";
    // Marcador PT no próprio dn preserva (release BR com tag de grupo).
    let dual = post_with_dn(title, "Bad.Monkey.S01E01.1080p.WEB-DL.DUAL.5.1-TGx");
    assert!(origin_is_br(&dual, title, &audit));
    // REMUX copia as faixas do disco: não contradiz.
    let remux = post_with_dn(title, "Bad.Monkey.S01E01.2160p.REMUX-ETHEL");
    assert!(origin_is_br(&remux, title, &audit));
    // Prova de arquivo com PT vence o dn.
    let mut medido = post_with_dn(title, "Bad.Monkey.S01E01.2160p.WEB.h265-ETHEL[TGx]");
    medido.proven_audio = Some("Dublado".into());
    assert!(origin_is_br(&medido, title, &audit));
    // Kill-switch AUDIO_AUDIT=false desliga o veto.
    let off = AudioAudit {
        enabled: false,
        ..AudioAudit::default()
    };
    let gringo = post_with_dn(title, "Bad.Monkey.S01E01.2160p.WEB.h265-ETHEL[TGx]");
    assert!(origin_is_br(&gringo, title, &off));
    // Post LEGENDADO não promete PT: magnet de cena EN é o anunciado.
    let leg_title = "S.W.A.T. 6ª Temporada (2022) E01 [1080p LEGENDADO]";
    let legendado = post_with_dn(
        leg_title,
        "S.W.A.T.2017.S06E01.Thai.Hard.1080p.AMZN.WEBRip.DDP5.1.x264-NTb[rartv]",
    );
    assert!(origin_is_br(&legendado, leg_title, &audit));
    // Prefixo "Dual Audio" do site com botão LEGENDADO (398 no magnets.db).
    let dual_leg = "Falling Skies 5ª Temporada Dual Audio – (2015) HDTV – – E04 [HDTV LEGENDADO]";
    let mut dual_leg_item = post_with_dn(dual_leg, "Falling.Skies.S05E04.HDTV.x264-KILLERS[ettv]");
    dual_leg_item.bank_br_dub = true;
    assert!(origin_is_br(&dual_leg_item, dual_leg, &audit));
    // "Nacional" no título é promessa de áudio original PT.
    let nac_word = "Carga Máxima (2023) WEB-DL Nacional [1080p WEB-DL DUBLADO 3.1 GB]";
    let nac_word_item = post_with_dn(nac_word, "Overhaul.2023.1080p.WEB.h264-EDITH[TGx]");
    assert!(origin_is_br(&nac_word_item, nac_word, &audit));
    // YTS/YIFY guardam só a faixa original: fonte de filme nacional nos sites
    // BR ("Tim Maia", nome igual em toda língua, nenhum meta o distingue).
    let tim = "Tim Maia (2014) [1080p BLU-RAY DUBLADO 2.61 GB]";
    let tim_item = post_with_dn(tim, "Tim Maia (2014) [1080p] [YTS.BZ]");
    assert!(origin_is_br(&tim_item, tim, &audit));
    // Obra nacional por outro grupo: o meta marca (original == pt != en);
    // "Bad Monkey" (original == en) não marca.
    let nac_title = "Ainda Estou Aqui (2024) [1080p WEB-DL DUBLADO]";
    let nac_dn = "Im.Still.Here.2024.1080p.WEB.h264-ETHEL[TGx]";
    let mut lote = vec![post_with_dn(nac_title, nac_dn)];
    assert!(
        !origin_is_br(&lote[0], nac_title, &audit),
        "sem o meta, o grupo EN veta"
    );
    let titulos = |original: &str, pt: &str, en: &str| PtTitleDualTitles {
        original: Some(original.into()),
        pt: Some(pt.into()),
        en: Some(en.into()),
    };
    apply_pt_original_work(
        &mut lote,
        Some(&titulos(
            "Ainda Estou Aqui",
            "Ainda Estou Aqui",
            "I'm Still Here",
        )),
    );
    assert!(origin_is_br(&lote[0], nac_title, &audit));
    let mut gringo_lote = vec![post_with_dn(
        title,
        "Bad.Monkey.S01E01.2160p.WEB.h265-ETHEL[TGx]",
    )];
    apply_pt_original_work(
        &mut gringo_lote,
        Some(&titulos("Bad Monkey", "Bad Monkey", "Bad Monkey")),
    );
    assert!(!origin_is_br(&gringo_lote[0], title, &audit));
    // Post sem dn (BR que não publica nome no magnet) segue BR pelo título.
    let sem_dn = RawItem {
        title: Some(title.into()),
        is_br: true,
        ..RawItem::default()
    };
    assert!(origin_is_br(&sem_dn, title, &audit));
}

#[test]
fn flag_br_gravado_pelo_no_japones_e_desmentido_pelo_titulo() {
    let audit = AudioAudit::default();
    let anime = "[sam] The Apothecary Diaries S01 | Kusuriya no Hitorigoto [Dual-Audio]\n[sam] Kusuriya no Hitorigoto - 09.mkv";
    let item = |indexer: &str, title: &str| RawItem {
        title: Some(title.into()),
        indexer: Some(indexer.into()),
        is_br: true,
        bank_br_dub: true,
        ..RawItem::default()
    };
    for indexer in ["NyaaSi", "mico"] {
        assert!(
            !origin_is_br(&item(indexer, anime), anime, &audit),
            "{indexer}"
        );
    }
    // Site BR de verdade: o card manda, o título não desmente.
    let br = "Presos no Gelo no Inverno 2020 [1080p DUAL]";
    for indexer in ["apachetorrent-cardigann", "Comando", "HDR Torrents"] {
        assert!(origin_is_br(&item(indexer, br), br, &audit), "{indexer}");
    }
    // Prova de arquivo em português passa por cima.
    let proven = RawItem {
        proven_audio: Some("Dublado".into()),
        ..item("NyaaSi", anime)
    };
    assert!(origin_is_br(&proven, anime, &audit));
}

#[test]
fn yts_gringo_republicado_por_site_br_so_vale_br_em_obra_nacional() {
    let audit = AudioAudit::default();
    let titles = |original: &str, pt: &str, en: &str| PtTitleDualTitles {
        original: Some(original.into()),
        pt: Some(pt.into()),
        en: Some(en.into()),
    };
    let br = |title: &str, dn: &str, bank_br_dub, works: PtTitleDualTitles| {
        let mut items = [RawItem {
            bank_br_dub,
            ..post_with_dn(title, dn)
        }];
        apply_pt_original_work(&mut items, Some(&works));
        origin_is_br(&items[0], title, &audit)
    };
    // Caso real da VPS: a Vaca publicou "DUAL" e o acervo herdou o dublado.
    let rocky = || titles("I Play Rocky", "Eu Sou o Rocky", "I Play Rocky");
    let dn = "I+Play+Rocky+(2026)+2160p+WEBRip+5.1+10Bit+x265+-YTS";
    assert!(!br("Eu Sou o Rocky (2026)", dn, true, rocky()));
    // O item REAL da VPS: título seco e sem herança (o post do acervo diz
    // LEGENDADO). Sem este caso a correção passou nos testes e não na produção.
    assert!(!br("Eu Sou o Rocky (2026)", dn, false, rocky()));
    // Outro grupo sem promessa de dublado segue BR.
    let ntb = "I.Play.Rocky.2026.1080p.AMZN.WEB-DL.DDP5.1.H.264-NTb";
    assert!(br("Eu Sou o Rocky (2026)", ntb, false, rocky()));
    assert!(!br(
        "Eu Sou o Rocky (2026) [1080p DUAL 2.36 GB]",
        dn,
        true,
        rocky()
    ));
    // LEGENDADO anuncia o áudio original; sinal PT no `dn` prova o arquivo.
    assert!(br(
        "Eu Sou o Rocky (2026) [1080p LEGENDADO]",
        dn,
        true,
        rocky()
    ));
    for site in [
        "HIDRATORRENTS.ORG.-LEGENDADO-..",
        "VAMOSTORRENT.COM.-PARTE-UNICA-..",
    ] {
        let repack = format!("{site}I+Play+Rocky+(2026)+[1080p]+[YTS.MX]");
        assert!(
            br("Eu Sou o Rocky (2026)", &repack, true, rocky()),
            "{site}"
        );
    }
    let dub_dn = "I.Play.Rocky.2026.1080p.DUBLADO-YTS";
    assert!(br("Eu Sou o Rocky (2026)", dub_dn, true, rocky()));
    // Nacional: título original português ou único preserva o YTS.
    let here = titles("Ainda Estou Aqui", "Ainda Estou Aqui", "I'm Still Here");
    let here_dn = "I+m+Still+Here+(2024)+1080p+BluRay+x264+-YTS";
    assert!(br("Ainda Estou Aqui (2024)", here_dn, true, here));
    let maia = titles("Tim Maia", "Tim Maia", "Tim Maia");
    let maia_dn = "Tim+Maia+(2014)+1080p+BluRay+x264+-YTS";
    assert!(br("Tim Maia (2014) [1080p NACIONAL]", maia_dn, true, maia));
}

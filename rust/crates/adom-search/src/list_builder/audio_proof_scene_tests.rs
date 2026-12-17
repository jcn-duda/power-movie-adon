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

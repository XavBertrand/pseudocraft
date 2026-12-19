
#[cfg(test)]
mod frozen_metamorphic {
    use super::*;
    use crate::inference::{EntitySpan, InferenceEngine, InferenceError, InferenceInput, NemoEntity, NemoOutput, NemoProfile};
    use crate::txt::{ByteSpan, NemoDisposition, ReviewDecision, TxtSession};

    fn native(src: &str, specs: &[(&str, &str, f32)]) -> EntityMap {
        specs.iter().map(|(surface, label, score)| {
            let start = src.find(surface).expect("fixture surface");
            let utf8 = [start, start + surface.len()];
            let char = utf8.map(|i| src[..i].chars().count());
            ((char, label.to_string()), Entity {char, utf8, label:label.to_string(), score:*score})
        }).collect()
    }
    fn signature(map: &EntityMap) -> Vec<([usize;2], [usize;2], String, u32)> {
        map.values().map(|r| (r.utf8, r.char, r.label.clone(), r.score.to_bits())).collect()
    }
    const ROWS: &[(&str,&str,f32)] = &[
        ("Éloi Berger", "person", 0.81),
        ("Éloi Berger", "full_name", 0.81),
        ("Éloi", "first_name", 0.92),
        ("Berger", "last_name", 0.92),
        ("Mila Terval", "full_name", 0.90),
    ];
    const NFC_PREFIX: &str = "Préambule : Éloi Berger a signé. Mila Terval confirme.\r\n";
    const NFD_PREFIX: &str = "Pre\u{301}ambule : Éloi Berger a signé. Mila Terval confirme.\r\n";

    struct Fixed(Option<NemoOutput>);
    impl InferenceEngine for Fixed {
        fn infer(&mut self, _: InferenceInput<'_>) -> Result<Vec<EntitySpan>, InferenceError> {
            panic!("frozen test may not use inference")
        }
        fn final_nemo_entities(&mut self, _: &str) -> Result<Option<NemoOutput>, InferenceError> {
            Ok(self.0.take())
        }
    }
    fn input(rows: Vec<NemoEntity>) -> Fixed {
        Fixed(Some(NemoOutput {
            profile: NemoProfile::ExperimentalS2, llm_enabled: false,
            evidence: Default::default(), entities: rows,
        }))
    }
    fn final_rows(projected: &EntityMap) -> Vec<NemoEntity> {
        // This is the boundary injection into the real adapter, not NeMo's scorer/arbitrator.
        projected.values().map(|e| NemoEntity {
            start: e.utf8[0], end: e.utf8[1], label: e.label.clone(), source:"fallback".into(),
            score:Some(0.0),
        }).collect()
    }
    fn span(src: &str, s: ByteSpan) -> &str { &src[s.start..s.end] }
    fn protected_restore(src: &str, rows: Vec<NemoEntity>) -> Vec<(String, NemoDisposition)> {
        let mut session = TxtSession::with_seed([42;32]);
        let mut report = session.detect(src.as_bytes(), &mut input(rows)).unwrap();
        let statuses = report.nemo_product_observations().iter().map(|r| {
            (src[r.raw.start..r.raw.end].to_owned(),r.disposition)
        }).collect::<Vec<_>>();
        let names = report.identifier_reviews().iter().map(|r|span(src,r.span())).collect::<Vec<_>>();
        assert_eq!(names, ["Éloi Berger","Mila Terval"]);
        assert!(statuses.iter().all(|(_, d)| *d == NemoDisposition::ReviewRequired));
        let plan = session.prepare_review(src.as_bytes(), &mut report).unwrap();
        let known = report.clone();
        report.resolve_export_review(src.as_bytes(), &plan, &[ReviewDecision::Automatic;2], &known).unwrap();
        let result = session.rewrite(src.as_bytes(), report).unwrap();
        assert_eq!(result.replacement_spans().len(),2);
        let output = std::str::from_utf8(&result.bytes).unwrap();
        assert!(output.contains("a signé.") && output.ends_with("confirme.\r\n"));
        assert!(!output.contains("Éloi Berger") && !output.contains("Mila Terval"));
        assert_eq!(result.restore(output).plain_text.as_bytes(),src.as_bytes());
        statuses
    }

    #[test]
    fn native_order_and_identical_duplicates_leave_projection_and_protection_unchanged() {
        let src = NFC_PREFIX;
        let expected = project_native_evidence(src,&native(src,ROWS)).unwrap();
        assert_eq!(expected.len(),2);
        let expected_status = protected_restore(src,final_rows(&expected));
        let mut reversed = ROWS.to_vec();
        reversed.reverse();
        for specs in [&reversed, &[reversed.clone(), reversed.clone()].concat()] {
            let map = native(src,specs);
            assert_eq!(map.len(),ROWS.len());
            let actual = project_native_evidence(src,&map).unwrap();
            assert_eq!(signature(&expected),signature(&actual));
            assert_eq!(protected_restore(src,final_rows(&actual)),expected_status);
        }
    }

    #[test]
    fn nfc_nfd_context_recomputes_bytes_before_projection_and_each_restore_is_exact() {
        let a = project_native_evidence(NFC_PREFIX,&native(NFC_PREFIX,ROWS)).unwrap();
        let b = project_native_evidence(NFD_PREFIX,&native(NFD_PREFIX,ROWS)).unwrap();
        assert_eq!(a.len(),2);
        assert_eq!(b.len(),2);
        assert_ne!(signature(&a),signature(&b));
        for (one,two) in a.values().zip(b.values()) {
            assert_eq!(one.label,two.label);
            assert_eq!(one.score.to_bits(),two.score.to_bits());
            assert_eq!(&NFC_PREFIX[one.utf8[0]..one.utf8[1]], &NFD_PREFIX[two.utf8[0]..two.utf8[1]]);
            assert_eq!(two.utf8.map(|n|n-1),one.utf8);
            assert_eq!(two.char.map(|n|n-1),one.char);
        }
        assert_eq!(protected_restore(NFC_PREFIX,final_rows(&a)),protected_restore(NFD_PREFIX,final_rows(&b)));
    }

    #[test]
    fn permuted_final_and_duplicated_final_are_invalid_inputs_not_metamorphic_equivalents() {
        let src = NFC_PREFIX;
        let rows = final_rows(&project_native_evidence(src,&native(src,ROWS)).unwrap());
        assert_eq!(rows.len(),2);
        let reversed = [rows[1].clone(),rows[0].clone()].to_vec();
        let duplicate = [rows[0].clone(),rows[0].clone(),rows[1].clone()].to_vec();
        for malformed in [reversed, duplicate] {
            let session = TxtSession::with_seed([42;32]);
            assert!(matches!(session.detect(src.as_bytes(),&mut input(malformed)),
               Err(crate::txt::TxtError::Inference(InferenceError::IncompleteAnalysis))));
        }
    }

    #[test]
    fn weak_org_rescue_selects_org_label_and_does_not_promote_it_out_of_review() {
        let src = "Conclusions : Ateliers des Peupliers déposent la pièce.";
        let a = [("Ateliers des Peupliers","organization_name",0.07),
            ("Ateliers des Peupliers","company_name",0.09),("Peupliers","first_name",0.71)];
        let b = [("Ateliers des Peupliers","company_name",0.07),
            ("Ateliers des Peupliers","organization_name",0.09),("Peupliers","first_name",0.71)];
        let x = project_native_evidence(src,&native(src,&a)).unwrap();
        let y = project_native_evidence(src,&native(src,&b)).unwrap();
        // Scores swapped by query: both weak rows still present; same designated label rescued.
        let rule = |m:&EntityMap| m.values().filter(|e|e.label=="organization_name").count();
        assert_eq!(rule(&x),1);
        assert_eq!(rule(&y),1);
        let c = [("Ateliers des Peupliers","company_name",0.07),("Peupliers","first_name",0.71)];
        let z = project_native_evidence(src,&native(src,&c)).unwrap();
        assert_eq!(rule(&z),0);
        // Keep only the rescued organization for injected final product input;
        // the actual upstream projected intermediate is allowed to overlap its suffix.
        let rows=final_rows(&x).into_iter().filter(|e|e.label=="organization_name").collect();
        let session=TxtSession::with_seed([42;32]);
        let report=session.detect(src.as_bytes(),&mut input(rows)).unwrap();
        assert_eq!(report.identifier_reviews().len(),1);
        assert_eq!(report.nemo_product_observations()[0].disposition,NemoDisposition::ReviewRequired);
    }
}

use nemo_gliner2_qualification::{infer, prepare};

use prepare::{Processor, Result, batch, labels, windows};
use serde::Deserialize;

#[derive(Deserialize)]
struct Input {
    docs: Vec<String>,
    cases: Vec<Case>,
}
#[derive(Deserialize)]
struct Case {
    inference_batch_size: usize,
    labels: Vec<String>,
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if let [mode, input, output] = args.as_slice()
        && mode == "nemo-replay"
    {
        use nemo_gliner2_qualification::nemo_pipeline::{Dataset, replay_dataset};
        let tape = Dataset::from_bytes(&std::fs::read(input)?)?;
        let report = replay_dataset(&tape)?;
        let file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(output)?;
        serde_json::to_writer_pretty(file, &report)?;
        let rows = report["documents"]
            .as_array()
            .ok_or("missing replay report rows")?;
        if rows
            .iter()
            .any(|r| r["differences"].as_array().is_none_or(|d| !d.is_empty()))
        {
            return Err("NeMo replay differs from the reference; see report".into());
        }
        Ok(())
    } else if let [mode, input, output, tokenizer, graphs, ort, port] = args.as_slice()
        && mode == "nemo-live"
    {
        run_live(input, output, tokenizer, graphs, ort, port.parse()?)
    } else if let [mode, input, output, tokenizer, graphs, ort] = args.as_slice()
        && mode == "nemo-no-llm"
    {
        run_native_benchmark(input, output, tokenizer, graphs, ort, None)
    } else if let [mode, input, output, tokenizer, graphs, ort, port] = args.as_slice()
        && mode == "nemo-native-llm"
    {
        run_native_benchmark(input, output, tokenizer, graphs, ort, Some(port.parse()?))
    } else {
        run_detector(&args)
    }
}

/// Paired native CPU benchmark. The deterministic arm takes no Qwen path
/// or server argument; the reference arm can use the existing loopback provider.
fn run_native_benchmark(
    input: &str,
    output: &str,
    tokenizer: &str,
    graphs: &str,
    library: &str,
    port: Option<u16>,
) -> Result<()> {
    use nemo_gliner2_qualification::{
        native,
        nemo_pipeline::Dataset,
        nemo_wire::{LocalQwen, PromptProfile},
    };
    use serde_json::json;
    use std::{path::Path, time::Instant};

    let suite = Dataset::from_bytes(&std::fs::read(input)?)?;
    let qwen = port.map(LocalQwen::connect).transpose()?;
    ort::init_from(library)
        .with_name("nemo-native-benchmark")
        .with_telemetry(false)
        .commit()?;
    let mut rows = Vec::new();
    for doc in &suite.documents {
        let start = Instant::now();
        let result = if let Some(qwen) = &qwen {
            native::analyze(
                &doc.text,
                Path::new(graphs),
                Path::new(tokenizer),
                "French legal documents",
                PromptProfile::Reference,
                &|| false,
                &mut |_| {},
                |_, prompt| qwen.complete(prompt),
            )
        } else {
            native::analyze_without_llm(
                &doc.text,
                Path::new(graphs),
                Path::new(tokenizer),
                &|| false,
                &mut |_| {},
                None,
                &mut |_| {},
            )
        }?;
        if result.validation_truncated || result.augmentation_truncated {
            return Err("native benchmark received truncated inference".into());
        }
        rows.push(json!({
            "id": doc.id, "llm_enabled": qwen.is_some(), "windows_examined": result.windows_examined,
            "validation_calls": result.validation_calls, "augmentation_calls": result.augmentation_calls,
            "elapsed_ms": start.elapsed().as_millis(), "final_entities": result.final_entities,
            "native_trace": result.evidence,
        }));
    }
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?;
    serde_json::to_writer_pretty(file, &json!({"documents": rows}))?;
    Ok(())
}

fn run_detector(args: &[String]) -> Result<()> {
    let [tokenizer, input, output, inference @ ..] = args else {
        return Err(
            "usage: nemo-gliner2-qualification TOKENIZER INPUT OUTPUT [GRAPH_DIR ORT_LIB]".into(),
        );
    };
    let runtime = match inference {
        [] => None,
        [dir, lib] => Some(infer::Runtime::from_paths(dir, lib)?),
        _ => return Err("expected both graph directory and ORT library".into()),
    };
    let input: Input = serde_json::from_slice(&std::fs::read(input)?)?;
    let windows = windows(&input.docs);
    let mut processor = Processor::from_path(tokenizer)?;
    let mut cases = Vec::new();
    for case in input.cases {
        if case.inference_batch_size == 0 {
            return Err("invalid batch size".into());
        }
        let labels = labels(&case.labels);
        let mut batches = Vec::new();
        let mut tensors = Vec::new();
        let mut entities = vec![infer::EntityMap::new(); input.docs.len()];
        for group in windows.chunks(case.inference_batch_size) {
            let rows = group
                .iter()
                .map(|w| processor.row(&input.docs[w.document][w.byte[0]..w.byte[1]], &labels))
                .collect::<Result<Vec<_>>>()?;
            let trace = batch(&rows);
            if let Some(runtime) = &runtime {
                tensors.push(runtime.execute(&trace, &rows, group, &labels, &mut entities)?);
            }
            batches.push(trace);
        }
        cases.push(serde_json::json!({"preprocessing": batches, "tensors": tensors,
            "entities":entities.into_iter().map(|doc| doc.into_values().collect::<Vec<_>>()).collect::<Vec<_>>()}));
    }
    serde_json::to_writer(
        std::fs::File::create(output)?,
        &serde_json::json!({"windows":windows,"cases":cases}),
    )?;
    Ok(())
}

fn run_live(
    input: &str,
    output: &str,
    tokenizer: &str,
    graphs: &str,
    ort: &str,
    port: u16,
) -> Result<()> {
    use nemo_gliner2_qualification::{
        nemo_pipeline::{Dataset, full_view, run_document, source_ref},
        nemo_wire::LocalQwen,
    };
    use serde_json::json;
    let suite = Dataset::from_bytes(&std::fs::read(input)?)?;
    let qwen = LocalQwen::connect(port)?;
    let native = infer::Runtime::from_paths(graphs, ort)?;
    let mut processor = Processor::from_path(tokenizer)?;
    let mut rows = Vec::new();
    for doc in &suite.documents {
        let docs = std::slice::from_ref(&doc.text);
        let windows = windows(docs);
        let model_labels = labels(&doc.detector.labels);
        let mut detections = vec![infer::EntityMap::new()];
        for group in windows.chunks(32) {
            let group_rows = group
                .iter()
                .map(|w| processor.row(&doc.text[w.byte[0]..w.byte[1]], &model_labels))
                .collect::<Result<Vec<_>>>()?;
            native.execute(
                &batch(&group_rows),
                &group_rows,
                group,
                &model_labels,
                &mut detections,
            )?;
        }
        let reference = source_ref(&doc.id);
        let mut observations = Vec::new();
        for (i, entity) in detections[0].values().enumerate() {
            let value = doc
                .text
                .get(entity.utf8[0]..entity.utf8[1])
                .ok_or("native GLiNER source offset invalid")?;
            observations.push(json!({
                "detection_result_id":"r1","observation_id":format!("o{}",i+1),
                "source_text_ref":reference,"value":value,"label":entity.label,
                "start_position":entity.char[0],"end_position":entity.char[1],"source_kind":"initial_detector",
                "source_instance":"gliner-pii-detector","admission_route":"llm_validation",
                "native_score": f64::from(entity.score),
            }));
        }
        let seed = json!({
            "detection_result_id":"r1","observations":observations,
            "source_view":full_view(doc),"source_instance":"gliner-pii-detector","source_kind":"initial_detector",
        });
        let result = run_document(
            doc,
            &seed,
            &suite.data_summary,
            &suite.recipe_suffixes,
            |_, prompt| qwen.complete(prompt),
        )?;
        let reference_responses = &doc.llm_responses;
        let actual = result["completions"]
            .as_array()
            .ok_or("missing native LLM trace")?;
        let comparison = actual.iter().zip(reference_responses).map(|(entry, n1)| {
            let generation = &entry["completion"];
            json!({
                "stage":entry["stage"],
                "same_prompt":generation["wire_prompt_sha256"] == n1.wire_prompt_sha256,
                "same_rendered_template":generation["rendered_prompt_sha256"] == n1.rendered_prompt_sha256,
                "same_reply":generation["reply"] == n1.reply,
                "N1_finish_reason":n1.finish_reason,"rust_finish_reason":generation["finish_reason"],
            })
        }).collect::<Vec<_>>();
        rows.push(json!({
            "id":doc.id,"native_seed_detection_result":seed,"result":result,
            "comparison_to_n1_generation":comparison,
            "N1_call_count":reference_responses.len(),"rust_call_count":actual.len(),
        }));
    }
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)?;
    serde_json::to_writer_pretty(file, &json!({"synthetic":true,"documents":rows}))?;
    Ok(())
}

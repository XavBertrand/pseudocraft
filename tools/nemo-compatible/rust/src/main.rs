mod infer;
mod prepare;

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
    let [tokenizer, input, output, inference @ ..] = args.as_slice() else {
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

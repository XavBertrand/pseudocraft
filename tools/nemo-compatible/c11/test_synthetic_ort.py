import argparse
import json
import subprocess
import tempfile
from pathlib import Path
import numpy as np
import onnx as o
from onnx import helper as h, TensorProto as T, numpy_helper
cli = argparse.ArgumentParser(description="Exercise the real ORT ABI with tiny synthetic graphs, not model weights.")
cli.add_argument("--runner", type=Path, required=True)
cli.add_argument("--ort", type=Path, required=True)
args = cli.parse_args()
tmp = tempfile.TemporaryDirectory(prefix="c11-synthetic-abi-")
out = Path(tmp.name)
def write(name,inputs,outputs,nodes,init=()):
    m=h.make_model(h.make_graph(nodes,name,inputs,outputs,list(init)),opset_imports=[h.make_opsetid('',18)],ir_version=10)
    o.checker.check_model(m)
    o.save(m,out/f'{name}.onnx')
val=h.make_tensor_value_info
write('encoder_fp32',[val('input_ids',T.INT64,[1,'s']),val('attention_mask',T.INT64,[1,'s'])],
      [val('last_hidden_state',T.FLOAT,[1,'s',1])],
      [h.make_node('Cast',['input_ids'],['f'],to=T.FLOAT),h.make_node('Unsqueeze',['f','axis'],['last_hidden_state'])],
      [numpy_helper.from_array(np.array([2],np.int64),'axis')])
Q=8
def init(x,v,d): return numpy_helper.from_array(np.array(v,d),x)
def build_head(L):
    outputs=[val('cand_indices',T.INT64,[1,Q,1,2]),val('pair_logits',T.FLOAT,[1,Q,1]),val('cand_valid',T.BOOL,[1,Q,1]),
             val('null_logits',T.FLOAT,[1,Q]),val('count_log_rates',T.FLOAT,[1,Q])]
    initial=[init('indices',np.tile([0,1],(1,Q,1,1)),np.int64),
             init('logits',np.full((1,Q,1),3),np.float32),
             init('valid',np.ones((1,Q,1)),bool),
             init('nulls',np.full((1,Q),-2),np.float32),
             init('counts',np.zeros((1,Q)),np.float32)]
    write(f'boundary_head_L{L}_fp32',[val('text_states',T.FLOAT,[1,L,1]),val('text_mask',T.INT64,[1,L]),
                                  val('query_states',T.FLOAT,[1,Q,1]),val('query_mask',T.INT64,[1,Q])],
          outputs,[h.make_node('Identity',[a.name],[b.name]) for a,b in zip(initial,outputs)],initial)
for bucket in [64,128,256]:
    build_head(bucket)
(out/'boundary_manifest.json').write_text(json.dumps(dict(architecture='boundary',hidden_size=1,pool_size=1,
    length_buckets=[64,128,256],enable_abstention=True,abstention_threshold=.5,token_pooling='first',
    pair_temperature=1,adaptive_threshold=False,max_position_embeddings=512)))
specials=['[P]','[E]','[C]','[R]','[L]','[SEP_TEXT]','[SEP_STRUCT]','[DESCRIPTION]','[EXAMPLE]','[OUTPUT]']
(out/'tokenizer.json').write_text(json.dumps(dict(version='1.0',truncation=None,padding=None,added_tokens=[],
    normalizer=None,pre_tokenizer=None,post_processor=None,decoder=None,
    model=dict(type='WordLevel',vocab={x:i for i,x in enumerate(['[UNK]',*specials])},unk_token='[UNK]'))))
labels=['person','organization_name','email','phone_number','address','date_of_birth','iban','employee_id']
texts=['Élodie parle.', 'Noé écrit au service.', 'Alex '+'dit '+('le ministère répond. '*20)]
cases=[]
for text in texts:
    first=text.split()[0]; end=len(first.encode())
    cases.append(dict(text=text,labels=labels,threshold=.2,expected=[
        dict(start=0,end=end,label=label,score=0.9525741) for label in labels]))
(out/'reference.json').write_text(json.dumps(dict(schema=1,cases=cases)))

command = [str(args.runner.resolve()), "--pack", str(out), "--reference", str(out / "reference.json"), "--ort", str(args.ort.resolve())]
subprocess.run(command, check=True)
cases[0]["expected"][0]["score"] = 0.21
(out / "reference.json").write_text(json.dumps(dict(schema=1, cases=cases)))
if subprocess.run(command).returncode == 0:
    raise SystemExit("Incorrect confidence unexpectedly passed")
print("Synthetic ABI gate rejects altered reference scores.")
tmp.cleanup()

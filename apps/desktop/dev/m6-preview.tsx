import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import "../src/style.css";
import "../src/desk.css";
import type { BackendConnection, CaseReview, ImportProgress, CaseView, DocumentRecord, NameAction, NameMap, ReviewDraft } from "../src/types/workspace";

const lastUsedAt = Date.parse("2026-12-03T14:30:00");
const cases = ["Atelier Boréal", "Rivages · pièces sociales", "Dossier annuel fictif"].map((name,i)=>({name,id:String(i),activeRevision:"fixture",lastUsedAt}));
const doc: DocumentRecord = {id:"export",state:"published",error:null,revisionId:"fixture",sourceName:"Contrat de travail.txt",destinationPath:String.raw`C:\Dossiers fictifs\Contrat de travail.anon.txt`,processedAt:lastUsedAt,format:"txt",substitutions:4};
// "?noms": the saved copy keeps its names review; an older one does not.
const namesCopy: DocumentRecord = {...doc, sourceName:"Note fictive.txt", destinationPath:String.raw`C:\Dossiers fictifs\Note fictive.anon.txt`, canEditMappings:true, namesReview:true};
const documents = () => new URLSearchParams(location.search).has("noms")
  ? [namesCopy, {...namesCopy, id:"replaced", processedAt:lastUsedAt - 3_600_000, replaced:true},
    {...doc, id:"old", processedAt:lastUsedAt - 86_400_000}] : [doc];
const view = (id: string): CaseView => ({selection:{caseId:id,generation:Number(id)+1},case:cases[Number(id)],documents:id==="0"?documents():[],mappingCount:id==="0"?4:0});
const source = "Contrat de travail fictif\n\nEmployeur : Atelier Boréal\nReprésentante : Élise Martel\nCourriel : elise@example.invalid\nVille : Belrive\n\nRéférence de test : RH-EXEMPLE";
const fields = [["Atelier Boréal","organization"],["Élise Martel","person"],["elise@example.invalid","email"],["Belrive","location"]] as const;
const span = (value:string)=>({start:new TextEncoder().encode(source.slice(0,source.indexOf(value))).length,end:new TextEncoder().encode(source.slice(0,source.indexOf(value)+value.length)).length});
const review = (s:CaseView["selection"]):CaseReview=>({selection:s, token:"preview",filename:"Contrat de travail.txt",format:"txt",revisionId:"fixture",text:source,entities:fields.map(([v,category],index)=>({...span(v),index,category,source:"model"}))});
const scan = document.createElement("canvas");
scan.width = 600; scan.height = 520;
const ink = scan.getContext("2d");
if (ink) {
  ink.fillStyle = "#fff"; ink.fillRect(0,0,600,520);
  ink.fillStyle = "#212a28"; ink.font = "26px Georgia";
  ink.fillText("Pièce de démonstration",60,95);
  ink.font = "17px sans-serif";
  ink.fillText("Cette page est un spécimen fictif.",60,148);
  ink.fillText("Référence : DOSSIER-EXEMPLE",60,184);
}
const scanImage = scan.toDataURL("image/png").split(",")[1];
// "?noms": a names review with its three sections. Every value is invented.
const namesText = "Élise Martel, née le 2 avril 1970 à Belrive. Revue à Belrive le 9 juin 2021 par Zorvany. Lot 44.";
const spot = (value:string, after = 0) => {
  const start = namesText.indexOf(value, after);
  const bytes = (to:number) => new TextEncoder().encode(namesText.slice(0, to)).length;
  return {start:bytes(start), end:bytes(start + value.length)};
};
const towns = [spot("Belrive"), spot("Belrive", namesText.indexOf("Belrive") + 1)];
/** A rough imitation of the native recomputation, enough to try the screen. */
function namesMap(actions: NameAction[]): NameMap {
  const has = (kind: NameAction["action"]) => actions.some(action => action.action === kind);
  const town = {original:"Belrive", occurrences:towns};
  const day = {original:"9 juin 2021", occurrences:[spot("9 juin 2021")]};
  const declared = actions.find(action => action.action === "declare_place" || action.action === "declare_organization");
  return {
    revision:`demo-${actions.length}`, names:[],
    candidates: declared ? [] : [{key:"zorvany", surface:"Zorvany", reason:"model_person_not_admitted", occurrences:[spot("Zorvany")]}],
    replaced:[
      {kind:"birth_date", original:"2 avril 1970", replacement:"17 mai 1970", occurrences:[spot("2 avril 1970")], canKeep:true},
      ...(has("keep_value") ? [] : [{...town, kind:"place" as const, replacement:"Valmont", canKeep:true}]),
      ...(has("replace_kept") ? [{...day, kind:"date" as const, replacement:"3 juin 2021", canKeep:true}] : []),
      ...(declared ? [{kind:declared.action === "declare_place" ? "place" as const : "organization" as const,
        original:"Zorvany", replacement:"Bellecombe", occurrences:[spot("Zorvany")], canKeep:true}] : []),
    ],
    kept:[
      ...(has("replace_kept") ? [] : [{...day, reason:"model_birth_label" as const, canReplace:true}]),
      {original:"44", reason:"public_number", occurrences:[spot("44")], canReplace:true},
      ...(has("keep_value") ? [{...town, reason:"user_kept" as const, canReplace:false}] : []),
    ],
  };
}
const namesDraft = (actions: NameAction[]): ReviewDraft => ({token:"preview", filename:"Note fictive.txt", format:"txt", text:namesText,
  entities:[{...spot("Élise Martel"), index:0, category:"person", source:"rule"}], analysisRoute:"c11_names",
  names:namesMap(actions), nameDecisions:actions});
const demoNames = new URLSearchParams(location.search).has("noms");
// "?premier": no case and no detection model. "?lecture": a reading which never ends.
const query = new URLSearchParams(location.search);
let report: (event: ImportProgress) => void = () => {};
const connect = async ():Promise<BackendConnection>=>({
  info:{mode:"native_experimental",local_only:true,real_document_processing:true,reveal_mock_file:false,copy_mock_file:false,copy_text:true},
  cases:{
    initialize:async()=>({cases:query.has("premier")?[]:cases,issues:[]}),create:async()=>view("0"),open:async id=>id!==null?view(id):null,
    rename:async s=>view(s.caseId).case,delete:async()=>{},history:async s=>view(s.caseId),
    modelStatus:async()=>query.has("premier")
      ? {state:"failed",error:"model_missing",ocr:{state:"failed",error:"ocr_model_missing"}}
      : {state:"ready",ocr:{state:"ready"},orientation:{state:"ready"}},downloadModels:async()=>{},importModelPack:async()=>true,
    pickDocument:async s=>query.has("lecture")
      ? new Promise<never>(()=>report({selection:s,importId:1,stage:"review",elapsedMs:12000}))
      : new URLSearchParams(location.search).has("ocr")
      ? {kind:"ocr",page:{page:0,pageCount:1,image:scanImage,lines:[{text:"Pièce de démonstration",bounds:[0.09,0.13,0.59,0.2]},{text:"Cette page est un spécimen fictif.",bounds:[0.09,0.25,0.53,0.3]}]}}
      : {kind:"review",review:demoNames ? {...namesDraft([]), selection:s, revisionId:"fixture"} : review(s)},
    cancelImport:async()=>false,onImportProgress:async handler=>{report=handler;return()=>{}},
    closeOcrPreview:async()=>{},review:async s=>review(s),
    decideNames:async (_s,_t,_revision,actions)=>({review:namesDraft(actions), decisions:[], droppedDecisions:0}),
    approve:async()=>({token:"preview",filename:"Contrat de travail.anon.txt",substitutions:4,text:source.replace("Élise Martel","Sarah Lenoir").replace("Atelier Boréal","Groupe des Lisières").replace("elise@example.invalid","contact@courrier.invalid").replace("Belrive","Bellecombe")}),
    resumeReview:async()=>{},cancel:async()=>{},onDrop:async()=>()=>{},exportFile:async()=>demoNames?namesCopy:doc,
    prepareReview:async()=>({prepared:{stamp:"s".repeat(64), replacements:namesMap([]).replaced.flatMap(value=>
      value.occurrences.map(at=>({...at, category:"person" as const, replacement:value.replacement})))
      .concat({...spot("Élise Martel"), category:"person" as const, replacement:"Sarah Lenoir"})}}),
    reopenMappings:async s=>({...namesDraft([]), selection:s, revisionId:"fixture"}),
    verify:async()=>{},reveal:async()=>{},copyFile:async()=>{},copyText:async()=>{},
    restore:async(_s,_t,text)=>({plain_text:text.replace("Sarah Lenoir","Élise Martel"),segments:[{text:text.replace("Sarah Lenoir","Élise Martel"),is_restored:true,original_pseudonym:"Sarah Lenoir"}],restored_count:1}),
  },
});
createRoot(document.getElementById("root")!).render(<App connect={connect} />);

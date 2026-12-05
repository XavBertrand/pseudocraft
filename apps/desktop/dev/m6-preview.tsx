import { createRoot } from "react-dom/client";
import { App } from "../src/App";
import "../src/style.css";
import "../src/desk.css";
import type { BackendConnection, CaseReview, CaseView, DocumentRecord } from "../src/types/workspace";

const lastUsedAt = Date.parse("2026-12-03T14:30:00");
const cases = ["Atelier Boréal", "Rivages · pièces sociales", "Dossier annuel fictif"].map((name,i)=>({name,id:String(i),activeRevision:"fixture",lastUsedAt}));
const doc: DocumentRecord = {id:"export",state:"published",error:null,revisionId:"fixture",sourceName:"Contrat de travail.txt",destinationPath:String.raw`C:\Dossiers fictifs\Contrat de travail.anon.txt`,processedAt:lastUsedAt,format:"txt",substitutions:4};
const view = (id: string): CaseView => ({selection:{caseId:id,generation:Number(id)+1},case:cases[Number(id)],documents:id==="0"?[doc]:[],mappingCount:id==="0"?4:0});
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
const connect = async ():Promise<BackendConnection>=>({
  info:{mode:"native_experimental",local_only:true,real_document_processing:true,reveal_mock_file:false,copy_mock_file:false,copy_text:true},
  cases:{
    initialize:async()=>({cases,issues:[]}),create:async()=>view("0"),open:async id=>id!==null?view(id):null,
    rename:async s=>view(s.caseId).case,delete:async()=>{},history:async s=>view(s.caseId),
    modelStatus:async()=>({state:"ready",ocr:{state:"ready"},orientation:{state:"ready"}}),downloadModels:async()=>{},importModelPack:async()=>true,
    pickDocument:async s=>new URLSearchParams(location.search).has("ocr")
      ? {kind:"ocr",page:{page:0,pageCount:1,image:scanImage,lines:[{text:"Pièce de démonstration",bounds:[0.09,0.13,0.59,0.2]},{text:"Cette page est un spécimen fictif.",bounds:[0.09,0.25,0.53,0.3]}]}}
      : {kind:"review",review:review(s)},
    cancelImport:async()=>false,onImportProgress:async()=>()=>{},
    closeOcrPreview:async()=>{},review:async s=>review(s),
    approve:async()=>({token:"preview",filename:"Contrat de travail.anon.txt",substitutions:4,text:source.replace("Élise Martel","Sarah Lenoir").replace("Atelier Boréal","Groupe des Lisières").replace("elise@example.invalid","contact@courrier.invalid").replace("Belrive","Bellecombe")}),
    resumeReview:async()=>{},cancel:async()=>{},onDrop:async()=>()=>{},exportFile:async()=>doc,
    verify:async()=>{},reveal:async()=>{},copyFile:async()=>{},copyText:async()=>{},
    restore:async(_s,_t,text)=>({plain_text:text.replace("Sarah Lenoir","Élise Martel"),segments:[{text:text.replace("Sarah Lenoir","Élise Martel"),is_restored:true,original_pseudonym:"Sarah Lenoir"}],restored_count:1}),
  },
});
createRoot(document.getElementById("root")!).render(<App connect={connect} />);

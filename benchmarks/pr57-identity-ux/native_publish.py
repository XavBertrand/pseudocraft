"""Shared terminal pathway: publish real TXT, restart, exact restore of both forms."""
import hashlib
from pathlib import Path
import time

def finish(driver, native, exe, work, trace, case_name, original):
    def click(label, name):
        return trace.action(lambda:driver.button(label),input='pointer',action='click',
                            target_kind=name,semantic={'action':name})
    click('Aperçu avant export','open_preview')
    driver.locate("//pre[@aria-label='Texte pseudonymisé']")
    projection=driver.script('return document.querySelector(\'pre[aria-label="Texte pseudonymisé"]\').textContent')
    if not projection or projection.encode() == original:
        raise RuntimeError('No real protective TXT replacement prepared')
    destination=Path(work)/'witness.anon.txt'
    if destination.exists():
        raise RuntimeError('Unexpected pre-existing TXT export')
    trace.action(lambda:driver.dialog(exe,"//button[normalize-space(.)='Exporter le TXT']",
                 "Enregistrer le document pseudonymisé / Save pseudonymized document",destination,save=True),
                 input='pointer',action='click',target_kind='publish_txt',
                 semantic={'action':'publish'})
    driver.wait_for("""
       return [...document.querySelectorAll('[role=status]')].some(n=>n.textContent.includes('Fichier TXT exporté.')) &&
              !!document.querySelector('.case-history .history-status.published');
    ""","TXT publish acknowledged")
    output=destination.read_bytes()
    if not output or output == original:
        raise RuntimeError('TXT output absent or did not protect any range')
    old=native.process_ids(exe)
    if not old:
        raise RuntimeError('Missing native app PID before restart')
    driver.stop()
    trace.event('semantic',action='restart')
    for _ in range(80):
        if not native.process_ids(exe): break
        time.sleep(.15)
    else:
        raise RuntimeError('Previous native app did not exit')
    driver.start(exe)
    new=native.process_ids(exe)
    if not new or old & new:
        raise RuntimeError('New native app process not corroborated')
    trace.action(lambda:driver.click("//button[@aria-label="+native.literal(case_name)+"]"),
                 input='pointer',action='click',target_kind='open_case',semantic={'action':'reopen'})
    click('Restaurer une réponse','open_restore')
    picker = "//select[@id='restoration-export']/option[contains(., " + native.literal(destination.name) + ")]"
    trace.action(lambda:native.choose_option(driver,picker),input='pointer',action='click',
                 target_kind='producing_export',semantic={'action':'select_producing_export'})
    field="//textarea[@id='llm-response']"
    restored_original=original.decode('utf-8',errors='strict')
    revisions=[]
    for artifact in (projection,output.decode('utf-8',errors='strict')):
        rev=native.qualify_restoration(driver,field,destination.name,artifact,restored_original)
        if not rev:
            raise RuntimeError('A restoration did not bind to its producing TXT export')
        revisions.append(rev)
    if len(set(revisions)) != 1 or destination.read_bytes() != output:
        raise RuntimeError('Restoration revision/output mismatch')
    trace.proof('exact_restore_after_restart',True,
                output_sha256=hashlib.sha256(output).hexdigest(),
                original_sha256=hashlib.sha256(original).hexdigest(),output_bytes=len(output))
    # Caller must independently score exact initial/final spans and identity
    # partition; a successful restoration never certifies either of them.
    return output

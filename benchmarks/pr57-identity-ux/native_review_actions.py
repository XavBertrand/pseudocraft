"""Selectors for real review controls; no JavaScript-driven gestures or app-state mutation."""
def goto_review(driver, native, exe, fixture, trace, document_id):
    # This function is common to all arms and the evidence records the same
    # native interactions, rather than discounting baseline setup.
    click = lambda f,target,semantic=None: trace.action(
        f,input='pointer',action='click',target_kind=target,semantic=semantic)
    click(lambda:driver.button("Créer un dossier"),'create_case')
    case_name = "PC57 UX " + trace.mode + " " + document_id
    trace.action(lambda:driver.type("//label[normalize-space(text())='Nom du dossier']/input",case_name),
                 input='keyboard',action='key',target_kind='case_name')
    click(lambda:driver.button("Créer le dossier"),'confirm_case')
    driver.locate("//h1[normalize-space(.)=" + native.literal(case_name) + "]")
    source = fixture/'texts'/(document_id+'.txt')
    # The disposable runner's native dialog helper drives the picker; include
    # its opening pointer as setup. Exclude picker keystrokes equally across
    # arms, and report them as not instrumented instead of presenting totals
    # as a full import/export study.
    click(lambda:driver.dialog(exe,"//button[contains(@class,'drop-zone')]","Choisir un document",source),
          'open_native_picker',{'action':'import','document_id':document_id})
    driver.locate("//section[contains(@class,'identity-map')]")
    if driver.script("return !!document.querySelector('.demo-warning')"):
        raise RuntimeError('Unexpected demonstration UI')

def group_click(driver, trace, group_id, attribute, action):
    allowed={'data-group-toggle','data-group-navigate','data-group-confirm',
             'data-group-detached','data-group-alias','data-group-undo'}
    if attribute not in allowed or not str(group_id).isdigit():
        raise ValueError('Unrecognized exact group control')
    selector=f"//*[@data-identity-group='{group_id}']//*[@{attribute}]"
    trace.action(lambda:driver.click(selector),input='pointer',action='click',
                 target_kind='group_control',semantic={'action':action,'target_id':str(group_id)})
    trace.sample(driver)

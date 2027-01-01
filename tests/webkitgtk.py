"""Exercise the packaged Linux app with WebKitGTK's W3C driver."""

import os
import subprocess
from contextlib import contextmanager
from pathlib import Path
from tempfile import TemporaryDirectory, mkdtemp

from selenium.webdriver import Remote
from selenium.webdriver.common.by import By
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.support import expected_conditions as expected
from selenium.webdriver.support.ui import WebDriverWait
from selenium.webdriver.webkitgtk.options import Options
from selenium.webdriver.webkitgtk.service import Service


@contextmanager
def launch(home):
    options = Options()
    options.binary_location = str(Path('target/debug/agentdesk').resolve(strict=True))
    # WebKitGTK defaults to MiniBrowser, not the binary requested here.
    options.capabilities.pop('browserName', None)
    service = Service(env={
        **os.environ,
        'HOME': str(home),
        'XDG_DATA_HOME': str(home / 'data'),
        'XDG_CONFIG_HOME': str(home / 'config'),
        'XDG_CACHE_HOME': str(home / 'cache'),
        'TAURI_WEBVIEW_AUTOMATION': 'true',
    })
    service.start()
    try:
        with Remote(command_executor=service.service_url, options=options) as driver:
            try:
                yield WebDriverWait(driver, 15)
            except Exception:
                print(driver.find_element(By.TAG_NAME, 'body').text[:600])
                raise
    finally:
        service.stop()


def check_confirmation(wait, draft, message):
    summary = (By.CSS_SELECTOR, '.session-drafts summary')
    wait.until(expected.element_to_be_clickable(summary)).send_keys(Keys.SPACE)
    name = wait.until(expected.element_to_be_clickable((By.ID, 'session-draft-name')))
    name.send_keys('Coastal notes', Keys.ENTER)
    delete = (By.XPATH, "//details//button[.='Delete draft']")
    wait.until(expected.element_to_be_clickable(delete))
    edit = wait.until(expected.element_to_be_clickable(draft))
    assert edit.get_property('value') == ''
    edit.send_keys('Unsaved outline')
    wait.until(expected.element_to_be_clickable(delete)).send_keys(Keys.SPACE)
    assert wait.until(expected.visibility_of_element_located((By.ID, 'delete-draft-name'))).text == 'Coastal notes'
    cancel = (By.CSS_SELECTOR, 'dialog[open] button:focus')
    button = wait.until(expected.element_to_be_clickable(cancel))
    assert button.text == 'Cancel'
    button.send_keys(Keys.SPACE)
    wait.until(lambda driver: driver.switch_to.active_element == driver.find_element(*delete))
    assert edit.get_property('value') == 'Unsaved outline'
    wait.until(expected.element_to_be_clickable(delete)).send_keys(Keys.SPACE)
    confirm = (By.XPATH, "//dialog[@open]//button[.='Delete draft']")
    wait.until(expected.element_to_be_clickable(confirm)).send_keys(Keys.SPACE)
    wait.until(lambda driver: driver.switch_to.active_element == driver.find_element(*summary))
    assert edit.get_property('value') == message
    print('WebKitGTK: cancel kept the edit; confirmed deletion restored focus and the default draft.')


def session_history(wait, message, restore=False):
    request = message + ' Verify the linked review.' * 400

    def press(label):
        target = (By.XPATH, f"//button[normalize-space(.)='{label}']")
        wait.until(expected.element_to_be_clickable(target)).send_keys(Keys.SPACE)

    press('Sessions')
    if not restore:
        agent = wait.until(expected.element_to_be_clickable((By.NAME, 'agent')))
        agent.send_keys('Notes', Keys.ENTER)
        press('Use workspace draft')
        editor = wait.until(expected.element_to_be_clickable((By.CSS_SELECTOR, '.run-form textarea')))
        assert editor.get_property('value') == message
        editor.send_keys(Keys.END, request[len(message):])
        assert editor.get_property('value') == request
        press('Archive and close')
        confirm = (By.CSS_SELECTOR, 'dialog[open] button.primary')
        wait.until(expected.element_to_be_clickable(confirm)).send_keys(Keys.SPACE)
        verified = (By.XPATH, "//*[@role='status' and .='Compression verified.']")
        wait.until(expected.visibility_of_element_located(verified))
        print('WebKitGTK: verified compression before restart.')
        return
    press('Session history')
    row = (By.CSS_SELECTOR, '.history-rows button')
    wait.until(expected.element_to_be_clickable(row)).send_keys(Keys.SPACE)
    assert wait.until(expected.visibility_of_element_located((By.CSS_SELECTOR, '.saved-record pre'))).text == request
    press('Unarchive')
    restored = (By.XPATH, "//button[@aria-pressed='true' and normalize-space(.)='Restored · 1']")
    wait.until(expected.visibility_of_element_located(restored))
    wait.until(expected.element_to_be_clickable(row)).send_keys(Keys.SPACE)
    press('Continue in new session')
    draft = (By.CSS_SELECTOR, '.run-form textarea')
    assert wait.until(expected.visibility_of_element_located(draft)).get_property('value') == request
    press('Workspace')
    print('WebKitGTK: verified archived request after restart and continued in a new session.')


def verify(root, profile):
    repository = root / 'coast'
    subprocess.run(['git', 'init', '-q', '-b', 'main', repository], check=True)
    subprocess.run(['git', '-C', repository, '-c', 'user.name=Fixture', '-c',
                    'user.email=fixture@example.invalid', 'commit', '-qm', 'Fixture', '--allow-empty'], check=True)
    subprocess.run(['git', '-C', repository, 'worktree', 'add', '-qb', 'review', root / 'study'], check=True)
    draft = (By.ID, 'request-draft')
    message = 'Inspect the linked branch'
    with launch(profile) as wait:
        folder = wait.until(expected.element_to_be_clickable((By.ID, 'worktree-path')))
        folder.send_keys(str(repository))
        assert folder.get_property('value') == str(repository)
        wait.until(expected.element_to_be_clickable((By.CSS_SELECTOR, 'aside form button'))).click()
        wait.until(expected.visibility_of_element_located((By.XPATH, "//h2[bdi='coast']")))
        linked = (By.CSS_SELECTOR, 'section[aria-labelledby="linked-worktrees"] button')
        wait.until(expected.element_to_be_clickable(linked)).send_keys(Keys.SPACE)
        wait.until(expected.visibility_of_element_located((By.XPATH, "//h2[bdi='study']")))
        wait.until(expected.element_to_be_clickable(draft)).send_keys(message)
        save = (By.XPATH, "//button[normalize-space(.)='Save draft']")
        wait.until(expected.element_to_be_clickable(save)).click()
        wait.until(expected.visibility_of_element_located((By.XPATH, "//*[@role='status' and .='Draft saved locally']")))
        check_confirmation(wait, draft, message)
        session_history(wait, message)

    with launch(profile) as wait:
        restored = wait.until(expected.visibility_of_element_located(draft))
        assert restored.get_property('value') == message
        session_history(wait, message, restore=True)
        coast = (By.CSS_SELECTOR, "nav button[aria-label='coast main']")
        wait.until(expected.element_to_be_clickable(coast)).send_keys(Keys.SPACE)
        wait.until(expected.visibility_of_element_located((By.XPATH, "//h2[bdi='coast']")))
        assert wait.until(expected.visibility_of_element_located(draft)).get_property('value') == ''
    print('WebKitGTK: restored linked draft after restart and kept main checkout separate.')


if __name__ == '__main__':
    with TemporaryDirectory(prefix='agentdesk-webkit-') as folder:
        root = Path(folder)
        # WebKit helpers can flush profile data after WebDriver closes. On hosted
        # runners let job teardown remove that profile, not the checkout fixture.
        if os.environ.get('RUNNER_ENVIRONMENT') == 'github-hosted':
            home = Path(mkdtemp(prefix='agentdesk-home-', dir=os.environ['RUNNER_TEMP']))
        else:
            home = root
        verify(root, home)

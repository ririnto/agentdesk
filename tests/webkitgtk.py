"""Exercise the packaged Linux app with WebKitGTK's W3C driver."""

import os
import shutil
import subprocess
from contextlib import contextmanager
from pathlib import Path
from tempfile import TemporaryDirectory, mkdtemp
from time import monotonic

import gi
gi.require_version('Atspi', '2.0')
from gi.repository import Atspi, GLib
from selenium.webdriver import Remote
from selenium.webdriver.common.by import By
from selenium.webdriver.common.keys import Keys
from selenium.webdriver.support import expected_conditions as expected
from selenium.webdriver.support.ui import WebDriverWait
from selenium.webdriver.webkitgtk.options import Options
from selenium.webdriver.webkitgtk.service import Service

RESULTS = ('Changed since last audit: Simulation', 'No change in either journal\u2019s candidate evidence.')


@contextmanager
def launch(home, fixture):
    options = Options()
    options.binary_location = str(Path('target/debug/agentdesk').resolve(strict=True))
    # WebKitGTK defaults to MiniBrowser, not the binary requested here.
    options.capabilities.pop('browserName', None)
    service = Service(env={
        **fixture,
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


def audit(wait, home, restore=False):
    def key(selector):
        wait.until(expected.element_to_be_clickable((By.CSS_SELECTOR, selector))).send_keys(Keys.SPACE)

    key('.pull-identity > summary')
    form = '.pull-identity-form '
    fields = wait.until(expected.visibility_of_all_elements_located((By.CSS_SELECTOR, form + 'input')))
    fields[0].send_keys('fictional/atlas')
    fields[1].send_keys('1', Keys.ENTER)
    history = '.queue-evidence > details:not(.check-blocker) > summary'
    wait.until(expected.visibility_of_element_located((By.CSS_SELECTOR, history)))
    assert fields[1].parent.switch_to.active_element == fields[1]
    print('WebKitGTK: submitting the PR number kept the field focused.')
    key(history)
    button = wait.until(expected.element_to_be_clickable((By.CSS_SELECTOR, '.journal-audit button')))
    manual = (By.CSS_SELECTOR, '.audit-cadence input[value="0"]')
    minute = (By.CSS_SELECTOR, '.audit-cadence input[value="1"]')
    choice = wait.until(expected.element_to_be_clickable(minute))
    if restore:
        assert choice.is_selected()
        print('WebKitGTK: restored Every minute after restart.')
        key(history)
        return
    assert wait.until(expected.element_to_be_clickable(manual)).is_selected()
    journal = home / 'data/com.ririnto.agentdesk/queue-9-simulation.json'
    with observe() as verify_status:
        started = monotonic()
        choice.click()
        wait.until(expected.element_located_selection_state_to_be(minute, True))
        choice.send_keys(Keys.TAB)
        wait.until(lambda driver: driver.switch_to.active_element == button)
        with journal.open('x') as file:
            file.write('{')
        try:
            def check(result, timeout):
                status = (By.CSS_SELECTOR, '.journal-audit [role=status]')
                WebDriverWait(button.parent, timeout).until(expected.text_to_be_present_in_element(status, result))
                assert button.parent.switch_to.active_element == button
                verify_status(result)

            check(RESULTS[0], 90)
            assert monotonic() - started >= 59, 'Audit fired before its minute deadline'
            button.send_keys(Keys.SPACE)
            check(RESULTS[1], 15)
        finally:
            journal.unlink()
    key(history)
    wait.until(expected.staleness_of(button))
    wait.until(lambda driver: driver.switch_to.active_element == driver.find_element(By.CSS_SELECTOR, history))
    print('WebKitGTK: scheduled change, manual recheck, keyboard focus and journal dismissal verified.')


@contextmanager
def observe():
    desktop = Atspi.get_desktop(0)
    payloads = []
    focus = []

    def receive(event, *args):
        if isinstance(event.any_data, str) and event.any_data in RESULTS:
            payloads.append((event.type, event.any_data))
        if event.type == 'object:state-changed:focused' and event.detail1:
            focus.append(event.source)

    listener = Atspi.EventListener.new(receive)
    signals = ('object:announcement', 'object:text-changed:insert', 'object:state-changed:focused')

    def nodes(item):
        yield item
        for index in range(item.get_child_count()):
            child = item.get_child_at_index(index)
            if child:
                yield from nodes(child)

    def flush():
        context = GLib.MainContext.default()
        while context.pending():
            context.iteration(False)

    def verify(result):
        flush()
        assert button in focus, 'No AT-SPI focus event for the audit button'
        assert button.get_state_set().contains(Atspi.StateType.FOCUSED)
        for node in nodes(desktop):
            if node.get_role() == Atspi.Role.STATUS_BAR and node.get_attributes().get('live') == 'polite':
                for part in nodes(node):
                    if part.get_name() == result or ('Text' in part.get_interfaces() and Atspi.Text.get_text(part, 0, -1) == result):
                        flush()
                        print('AT-SPI polite status:', result, 'focus verified; exact payloads:', [kind for kind, payload in payloads if payload == result])
                        return
        raise AssertionError('Missing AT-SPI audit status')

    for signal in signals:
        listener.register(signal)
    try:
        # Connect to the WebKit accessibility tree before the timer fires.
        button = next(item for item in nodes(desktop) if item.get_name() == 'Audit local journals')
        flush()
        focus.clear()
        yield verify
    finally:
        for signal in signals:
            listener.deregister(signal)


def verify(root, profile):
    repository = root / 'coast'
    subprocess.run(['git', 'init', '-q', '-b', 'main', repository], check=True)
    subprocess.run(['git', '-C', repository, '-c', 'user.name=Fixture', '-c',
                    'user.email=fixture@example.invalid', 'commit', '-qm', 'Fixture', '--allow-empty'], check=True)
    subprocess.run(['git', '-C', repository, 'worktree', 'add', '-qb', 'review', root / 'study'], check=True)
    draft = (By.ID, 'request-draft')
    message = 'Inspect the linked branch'
    tools = root / 'bin'
    tools.mkdir()
    shutil.copy2('target/debug/examples/fixture_host', tools / 'gh')
    fixture = dict(os.environ, PATH=f'{tools}:/usr/bin:/bin')
    for field, ref in [('HEAD', 'HEAD'), ('TREE', 'HEAD^{tree}')]:
        value = subprocess.check_output(['git', '-C', repository, 'rev-parse', ref], text=True).strip()
        fixture['AGENTDESK_FIXTURE_' + field] = value
        fixture['AGENTDESK_FIXTURE_OTHER_' + field] = value
    Atspi.init()
    Atspi.get_desktop(0)
    with launch(profile, fixture) as wait:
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
        audit(wait, profile)
        session_history(wait, message)

    with launch(profile, fixture) as wait:
        restored = wait.until(expected.visibility_of_element_located(draft))
        assert restored.get_property('value') == message
        audit(wait, profile, restore=True)
        session_history(wait, message, restore=True)
        coast = (By.CSS_SELECTOR, "nav button[aria-label='coast main']")
        wait.until(expected.element_to_be_clickable(coast)).send_keys(Keys.SPACE)
        wait.until(expected.visibility_of_element_located((By.XPATH, "//h2[bdi='coast']")))
        assert wait.until(expected.visibility_of_element_located(draft)).get_property('value') == ''
    print('WebKitGTK: restored linked draft after restart and kept main checkout separate.')


if __name__ == '__main__':
    if not os.environ.get('DBUS_SESSION_BUS_ADDRESS') or os.environ.get('AGENTDESK_TEST_BUS') != 'private':
        raise RuntimeError('Use xvfb-run -a dbus-run-session -- env AGENTDESK_TEST_BUS=private /usr/bin/python3 tests/webkitgtk.py')
    with TemporaryDirectory(prefix='agentdesk-webkit-') as folder:
        root = Path(folder)
        # WebKit helpers can flush profile data after WebDriver closes. On hosted
        # runners let job teardown remove that profile, not the checkout fixture.
        if os.environ.get('RUNNER_ENVIRONMENT') == 'github-hosted':
            home = Path(mkdtemp(prefix='agentdesk-home-', dir=os.environ['RUNNER_TEMP']))
        else:
            home = root
        verify(root, home)

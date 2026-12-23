const { invoke } = window.__TAURI__.core;
const $ = (id) => document.getElementById(id);
const status = (text) => { $('status').textContent = text; };

invoke('saved_email')
  .then((email) => {
    if (email) { $('email').value = email; status('A login is saved.'); }
  })
  .catch((e) => status(String(e)));

$('form').addEventListener('submit', async (event) => {
  event.preventDefault();
  try {
    await invoke('save_credentials', { email: $('email').value, password: $('password').value });
    $('password').value = '';
    status('Saved.');
  } catch (e) {
    status(String(e));
  }
});

$('delete').addEventListener('click', async () => {
  try {
    await invoke('delete_credentials');
    $('form').reset();
    status('Removed.');
  } catch (e) {
    status(String(e));
  }
});

const discordStatus = (text) => { $('discord-status').textContent = text; };

invoke('discord_app_id')
  .then((id) => { if (id) $('discord-id').value = id; })
  .catch((e) => discordStatus(String(e)));

$('discord-form').addEventListener('submit', async (event) => {
  event.preventDefault();
  try {
    const id = $('discord-id').value.trim();
    await invoke('save_discord_app_id', { id });
    discordStatus(id ? 'Saved. Status appears within 15 seconds.' : 'Discord status is off.');
  } catch (e) {
    discordStatus(String(e));
  }
});

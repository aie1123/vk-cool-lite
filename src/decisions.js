// One native modal at a time. Labels, local paths and scheme names are plain text.
const modal = document.getElementById('decision');
export function confirmAction(title, message, action, image, art=false) {
  if (modal.open) return Promise.resolve(false);
  const choice=modal.querySelector('#keep-art');
  choice.hidden=!art;
  choice.querySelector('input').checked=false;
  const preview = modal.querySelector('img');
  preview.hidden = !image;
  if (image) preview.src = image;
  else preview.removeAttribute('src');
  modal.querySelector('h2').textContent = title;
  modal.querySelector('p').textContent = message;
  modal.querySelector('#decision-ok').textContent = action;
  return promptDialog(modal);
}

export function promptDialog(dialog) {
  if (dialog.open) return Promise.resolve(false);
  dialog.returnValue = 'cancel';
  return new Promise(resolve => {
    dialog.addEventListener('close', () => resolve(dialog.returnValue === 'ok'), {once:true});
    dialog.showModal();
  });
}

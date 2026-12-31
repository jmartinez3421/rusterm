# Integración de rust-term con zsh. La escribe la app: no la edites.
#
# rust-term arranca zsh con ZDOTDIR apuntando aquí. Lo primero es devolverlo a su valor, para que
# zsh siga leyendo los archivos del usuario como siempre.
if (( ${+RUST_TERM_ZDOTDIR} )); then
  export ZDOTDIR=$RUST_TERM_ZDOTDIR
  unset RUST_TERM_ZDOTDIR
else
  unset ZDOTDIR
fi
typeset -g _rust_term_key=$RUST_TERM_KEY
unset RUST_TERM_KEY

[[ -r ${ZDOTDIR:-$HOME}/.zshenv ]] && source ${ZDOTDIR:-$HOME}/.zshenv

if [[ -o interactive && -n $_rust_term_key ]]; then
  # Se instala en el primer prompt, después de .zshrc: así convive con temas y plugins.
  _rust_term_install() {
    precmd_functions=(${precmd_functions:#_rust_term_install})
    autoload -Uz add-zsh-hook add-zle-hook-widget
    add-zsh-hook precmd _rust_term_precmd
    add-zsh-hook preexec _rust_term_preexec
    add-zle-hook-widget line-init _rust_term_line_init
    add-zle-hook-widget line-pre-redraw _rust_term_line
    builtin print -rn -- $'\e]133;A\a' > $TTY
  }
  _rust_term_precmd() {
    builtin print -rn -- $'\e]133;D;'$?$'\a\e]133;A\a' > $TTY
  }
  _rust_term_preexec() {
    builtin print -rn -- $'\e]133;C\a' > $TTY
  }
  _rust_term_line_init() {
    typeset -g _rust_term_last=
    _rust_term_line
  }
  # Informa de la línea que se está editando, solo cuando cambia. La clave impide que la salida de
  # un programa se haga pasar por ella.
  _rust_term_line() {
    emulate -L zsh
    local text=$BUFFER
    local -i end=$(( CURSOR == $#BUFFER ))
    if [[ -n $PREBUFFER || $text == *[[:cntrl:]]* ]] || (( $#text > 1000 )); then
      text= end=0
    fi
    [[ "$end;$text" == "$_rust_term_last" ]] && return
    typeset -g _rust_term_last="$end;$text"
    builtin print -rn -- $'\e]6973;'"$_rust_term_key;$end;$text"$'\a' > $TTY
  }
  precmd_functions+=(_rust_term_install)
fi

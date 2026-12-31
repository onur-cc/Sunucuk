# Public settings of a release; nothing secret belongs here. See YAYIN-ADIMLARI.md.
# While Feed or Key is empty, the built programs have no self-update at all.
@{
    # Fixed https address every installed Sunucuk asks for a newer version.
    Feed  = 'https://github.com/onur-cc/Sunucuk/releases/latest/download/sunucuk.json'
    # Public key(s) from "snc release key", comma-separated while changing from one to another.
    Key   = 'xzlJK+Ex8zxNHH9y/5ACNYjHMdLCTXaDCsZ8qR6tzkI='
    # Where the zip of a version can be downloaded; {version} is replaced.
    Files = 'https://github.com/onur-cc/Sunucuk/releases/download/v{version}/sunucuk-{version}-win-x64.zip'
    # SHA-1 thumbprint of a code signing certificate in your certificate store; empty: not signed.
    Sign  = ''
}

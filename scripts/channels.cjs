const { execFileSync } = require('node:child_process')
const path = require('node:path')

const channels = {
  dev: { branch: 'build', name: 'Togle Dev', id: 'io.togle.app.dev', cli: 'togle-dev', mobile: 'dev' },
  beta: { branch: 'beta', name: 'Togle Beta', id: 'io.togle.app.beta', cli: 'togle-beta', mobile: 'beta' },
  stable: { branch: 'main', name: 'Togle', id: 'io.togle.app', cli: 'togle', mobile: 'production' }
}
function currentBranch() {
  try {
    return execFileSync('git', ['branch', '--show-current'], { cwd: path.resolve(__dirname, '..'),
      encoding: 'utf8', windowsHide: true, stdio: ['ignore', 'pipe', 'ignore'] }).trim()
  } catch { return '' }
}

function channelOn(branch) {
  return Object.keys(channels).find(channel => channels[channel].branch === branch)
}

function displayVersion(channel, version) {
  return channel === 'dev' ? version.split('-')[0] + '-dev' : version
}

function releaseChannel(branch, version, requested) {
  const channel = channelOn(branch)
  if (!channel || channel === 'dev' || (requested && requested !== channel)) {
    throw Error('Release Togle Beta from beta and Togle from main. Use npm run dev or npm run pack:dev on build.')
  }
  const format = channel === 'beta' ? /^\d+\.\d+\.\d+-beta\.\d+$/ : /^\d+\.\d+\.\d+$/
  if (!format.test(version)) throw Error('Choose a ' + channels[channel].name + ' release version for ' + branch + '.')
  return channel
}

module.exports = { channels, currentBranch, channelOn, displayVersion, releaseChannel }

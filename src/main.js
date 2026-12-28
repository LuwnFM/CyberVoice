import {mount} from 'svelte';
import App from './App.svelte';
import Overlay from './Overlay.svelte';
import './style.css';
mount(new URLSearchParams(location.search).has('overlay')?Overlay:App,
  {target:document.getElementById('app')});

import axios from 'axios'

/** Social backend client. Composables fall back to mock data when no base URL is configured. */
export const apiEnabled = !!import.meta.env.VITE_API_URL

export const api = axios.create({
  baseURL: import.meta.env.VITE_API_URL,
  withCredentials: true,
  timeout: 15000,
  headers: { 'Content-Type': 'application/json' },
})
